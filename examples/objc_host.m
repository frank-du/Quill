#import <Foundation/Foundation.h>
#import "quill.h"

// A small macOS Objective-C host using the same Foundation types and callbacks
// available to iOS. The default model/tool are deterministic and offline.
@interface DemoHost : NSObject <NSURLSessionDataDelegate>
@property(nonatomic) QuillHandle *quill;
@property(nonatomic) BOOL live;
@property(nonatomic) BOOL budgeted;
@property(nonatomic) BOOL finished;
@property(nonatomic) BOOL success;
@property(nonatomic) NSString *turnID;
@property(nonatomic) NSMutableDictionary<NSString *, NSURLSessionDataTask *> *tasks;
@property(nonatomic) NSMutableDictionary<NSString *, NSTimer *> *timers;
@property(nonatomic) NSURLSession *network;
- (NSDictionary *)command:(NSDictionary *)command;
- (void)consume:(NSArray<NSDictionary *> *)actions;
- (void)start:(NSString *)input;
@end

@implementation DemoHost
- (instancetype)init {
    if ((self = [super init])) {
        _quill = quill_create();
        _tasks = [NSMutableDictionary new];
        _timers = [NSMutableDictionary new];
        NSURLSessionConfiguration *config = NSURLSessionConfiguration.ephemeralSessionConfiguration;
        config.URLCache = nil;
        config.HTTPShouldSetCookies = NO;
        _network = [NSURLSession sessionWithConfiguration:config delegate:self delegateQueue:NSOperationQueue.mainQueue];
    }
    return self;
}

- (NSDictionary *)decode:(QuillBuffer)buffer {
    NSData *bytes = [NSData dataWithBytes:buffer.data length:buffer.len];
    quill_buffer_free(buffer);
    NSDictionary *reply = [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL];
    if (![reply[@"ok"] boolValue]) {
        fprintf(stderr, "Quill command failed: %s\n", [reply[@"error"] description].UTF8String ?: "invalid response");
        self.success = NO;
        self.finished = YES;
    }
    return reply;
}

- (NSDictionary *)command:(NSDictionary *)command {
    NSData *data = [NSJSONSerialization dataWithJSONObject:command options:0 error:NULL];
    return [self decode:quill_execute(self.quill, data.bytes, data.length)];
}

- (void)send:(NSDictionary *)command {
    NSDictionary *reply = [self command:command];
    [self consume:reply[@"actions"]];
}

- (void)start:(NSString *)input {
    self.finished = NO;
    self.success = NO;
    NSMutableDictionary *request = [[self command:@{@"type":@"session_begin", @"input":input}][@"data"] mutableCopy];
    if (!request) return;
    self.turnID = request[@"turnId"];
    request[@"toolNames"] = self.live ? @[] : @[@"route_minutes"];
    NSMutableDictionary *command = [@{@"type":@"start", @"request":request} mutableCopy];
    if (self.budgeted) {
        command[@"options"] = @{@"turnEvents":@YES, @"contextBudget":@{
            @"contextTokens":@256, @"reservedOutputTokens":@40, @"usesEstimatedInput":@YES}};
    }
    [self send:command];
}

// The fake model has a deterministic count. Real adapters count the exact
// formatted input, including tool descriptors and prompt template overhead.
static NSUInteger DemoInputTokens(NSDictionary *request) {
    return [request[@"messages"] count] * 20 + [request[@"tools"] count] * 5;
}

static NSDictionary *RouteCall(NSDictionary *arguments) {
    return @{@"text":@"", @"toolCall":@{@"toolCallId":NSUUID.UUID.UUIDString,
        @"name":@"route_minutes", @"arguments":arguments}};
}

- (void)generate:(NSDictionary *)action {
    NSDictionary *request = action[@"request"];
    NSArray *messages = request[@"messages"];
    NSDictionary *last = messages.lastObject;
    NSString *operation = action[@"operationId"];
    NSDictionary *reply = nil;
    if ([last[@"role"] isEqual:@"tool"]) {
        NSDictionary *data = last[@"data"];
        if (self.live) {
            self.success = ![data[@"isError"] boolValue] && (data[@"structuredContent"] || [data[@"content"] count]);
            if (!self.success) fprintf(stderr, "Remote tool error: %s\n", data.description.UTF8String);
            reply = @{@"text":self.success ? @"Remote tool returned weather location data." : @"Remote MCP call failed."};
        } else if ([data[@"error"][@"code"] isEqual:@"invalid_arguments"]) {
            printf("Model received invalid_arguments and retried.\n");
            reply = RouteCall(@{@"route":@"viewpoint"});
        } else {
            self.success = [data[@"minutes"] isEqual:@25];
            reply = @{@"text":@"The route takes 25 minutes."};
        }
    } else if (self.live) {
        NSString *toolName = nil;
        for (NSDictionary *tool in request[@"tools"]) {
            if ([tool[@"name"] containsString:@"openmeteo_search_locations"]) { toolName = tool[@"name"]; break; }
        }
        if (toolName) reply = @{@"text":@"", @"toolCall":@{@"toolCallId":NSUUID.UUID.UUIDString,@"name":toolName,@"arguments":@{@"name":@"Shenzhen"}}};
        else { self.success = NO; reply = @{@"text":@"MCP discovery unavailable."}; }
    } else if (messages.count > 1) {
        self.success = [[messages valueForKey:@"role"] containsObject:@"tool"];
        reply = @{@"text":@"We discussed a 25-minute route."};
    } else {
        reply = RouteCall(self.budgeted ? @{} : @{@"route":@"viewpoint"});
    }
    [self send:@{@"type":@"model_partial",@"operationId":operation,@"text":@"Thinking…"}];
    NSMutableDictionary *completion = [@{@"type":@"model_completed",@"operationId":operation,@"reply":reply} mutableCopy];
    if (self.budgeted) completion[@"actualInputTokens"] = @(DemoInputTokens(request));
    [self send:completion];
}

- (void)cancelTimer:(NSString *)operation {
    [self.timers[operation] invalidate];
    [self.timers removeObjectForKey:operation];
}

- (void)schedule:(NSString *)operation milliseconds:(NSNumber *)milliseconds {
    [self cancelTimer:operation];
    __weak DemoHost *weakSelf = self;
    self.timers[operation] = [NSTimer scheduledTimerWithTimeInterval:milliseconds.doubleValue / 1000.0 repeats:NO block:^(NSTimer *timer) {
        DemoHost *self = weakSelf;
        [self.timers removeObjectForKey:operation];
        [self send:@{@"type":@"timeout",@"operationId":operation}];
    }];
}

- (void)http:(NSDictionary *)description {
    NSString *operation = description[@"operationId"];
    NSURL *url = [NSURL URLWithString:description[@"url"]];
    NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:url];
    request.HTTPMethod = description[@"method"];
    request.timeoutInterval = [description[@"timeoutMs"] doubleValue] / 1000.0;
    request.allHTTPHeaderFields = description[@"headers"];
    if (description[@"body"]) request.HTTPBody = [NSJSONSerialization dataWithJSONObject:description[@"body"] options:0 error:NULL];
    NSURLSessionDataTask *task = [self.network dataTaskWithRequest:request];
    task.taskDescription = operation;
    self.tasks[operation] = task;
    [task resume];
}

- (void)consume:(NSArray<NSDictionary *> *)actions {
    for (NSDictionary *action in actions) {
        NSString *kind = action[@"type"];
        if ([kind isEqual:@"generate"]) [self generate:action];
        else if ([kind isEqual:@"measure_context"]) {
            [self send:@{@"type":@"context_measured", @"operationId":action[@"operationId"],
                @"inputTokens":@(DemoInputTokens(action[@"request"]))}];
        } else if ([kind isEqual:@"turn_event"]) {
            NSDictionary *event = action[@"event"];
            printf("%s %s\n", [event[@"kind"] UTF8String], [event[@"toolName"] UTF8String]);
        } else if ([kind isEqual:@"execute_tool"]) {
            NSString *operation = action[@"operationId"];
            // This local tool immediately finishes. A slow tool would schedule
            // action.timeoutMs, then cancel its timer when the callback arrives.
            [self send:@{@"type":@"tool_completed",@"operationId":operation,@"data":@{@"minutes":@25}}];
        } else if ([kind isEqual:@"http"]) [self http:action[@"request"]];
        else if ([kind isEqual:@"schedule_timeout"]) [self schedule:action[@"operationId"] milliseconds:action[@"timeoutMs"]];
        else if ([kind isEqual:@"cancel_timer"]) [self cancelTimer:action[@"operationId"]];
        else if ([kind isEqual:@"cancel_operation"]) {
            NSString *operation = action[@"operationId"];
            [self cancelTimer:operation];
            [self.tasks[operation] cancel];
            [self.tasks removeObjectForKey:operation];
        } else if ([kind isEqual:@"log"]) {
            printf("%s\n", [action[@"event"][@"event"] UTF8String]);
        } else if ([kind isEqual:@"turn_finished"]) {
            NSDictionary *result = action[@"result"];
            if ([result isKindOfClass:NSDictionary.class]) {
                printf("Answer: %s\n", [result[@"answer"] UTF8String]);
                if (self.budgeted) {
                    NSDictionary *budget = result[@"finalContextBudget"];
                    self.success = self.success && budget[@"inputTokens"] && budget[@"estimatedInputTokens"];
                    printf("Context: %lu input tokens, %lu/%lu history turns\n",
                        (unsigned long)[budget[@"inputTokens"] unsignedIntegerValue],
                        (unsigned long)[budget[@"historyTurnsRetained"] unsignedIntegerValue],
                        (unsigned long)[budget[@"historyTurnsAvailable"] unsignedIntegerValue]);
                }
                [self command:@{@"type":@"session_commit",@"result":result}];
            } else {
                self.success = NO;
                fprintf(stderr,"Turn failed: %s\n", [action[@"error"] description].UTF8String);
                [self command:@{@"type":@"session_discard",@"turnId":action[@"turnId"]}];
            }
            self.finished = YES;
        }
    }
}

// All callbacks arrive on the same main queue that owns the Quill handle.
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))completionHandler {
    completionHandler(nil); // never forward tool arguments to a redirected endpoint
}

- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task
 didReceiveResponse:(NSURLResponse *)response completionHandler:(void (^)(NSURLSessionResponseDisposition))completionHandler {
    NSString *operation = task.taskDescription;
    if (!self.tasks[operation]) { completionHandler(NSURLSessionResponseCancel); return; }
    NSHTTPURLResponse *http = (NSHTTPURLResponse *)response;
    NSMutableDictionary *headers = [NSMutableDictionary new];
    for (id field in http.allHeaderFields) headers[[field description]] = [http.allHeaderFields[field] description];
    NSDictionary *reply = [self command:@{@"type":@"http_head",@"operationId":operation,@"status":@(http.statusCode),@"headers":headers}];
    completionHandler(NSURLSessionResponseAllow);
    [self consume:reply[@"actions"]];
}

- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    NSString *operation = task.taskDescription;
    if (!self.tasks[operation]) return;
    NSData *identifier = [operation dataUsingEncoding:NSUTF8StringEncoding];
    NSDictionary *reply = [self decode:quill_http_data(self.quill, identifier.bytes, identifier.length, data.bytes, data.length)];
    [self consume:reply[@"actions"]];
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    NSString *operation = task.taskDescription;
    if (!self.tasks[operation]) return;
    [self.tasks removeObjectForKey:operation];
    if (error) [self send:@{@"type":@"http_failed",@"operationId":operation,@"error":@{@"kind":@"mcp",@"message":error.localizedDescription}}];
    else [self send:@{@"type":@"http_finished",@"operationId":operation}];
}
@end

static BOOL Wait(DemoHost *host) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:45];
    while (!host.finished && [deadline timeIntervalSinceNow] > 0) {
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    }
    if (!host.finished) {
        [host consume:[host command:@{@"type":@"cancel",@"runId":host.turnID}][@"actions"]];
        return NO;
    }
    return host.success;
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        printf("Quill %s\n",quill_version());
        DemoHost *host = [DemoHost new];
        if (!host.quill) return 1;
        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--live") == 0) host.live = YES;
            else if (strcmp(argv[i], "--v04") == 0) host.budgeted = YES;
        }
        NSNumber *loggingEnabled = host.budgeted ? @NO : @YES;
        NSDictionary *configuration = [host command:@{@"type":@"configure",@"config":@{@"loggingEnabled":loggingEnabled}}];
        if (![configuration[@"ok"] boolValue]) {
            [host.network invalidateAndCancel];
            quill_destroy(host.quill);
            return 1;
        }
        if (host.live) {
            NSDictionary *server = [host command:@{@"type":@"mcp_add",@"name":@"Open-Meteo",@"endpoint":@"https://open-meteo.caseyjhand.com/mcp"}][@"data"];
            [host command:@{@"type":@"mcp_select",@"serverId":server[@"serverId"],@"toolNames":@[@"openmeteo_search_locations"]}];
        } else {
            [host command:@{@"type":@"replace_tools",@"tools":@[@{@"name":@"route_minutes",@"description":@"Route duration",@"parameters":@{@"type":@"object",@"properties":@{@"route":@{@"type":@"string"}},@"required":@[@"route"]}}]}];
        }
        [host start:host.live ? @"Find Shenzhen" : @"How long to the viewpoint?"];
        BOOL passed = Wait(host);
        if (passed && !host.live) {
            [host start:@"What was the previous result?"];
            passed = Wait(host);
            NSArray *history = [host command:@{@"type":@"session_snapshot"}][@"data"][@"history"];
            passed = passed && history.count == (host.budgeted ? 8 : 6);
        }
        // Give a best-effort MCP DELETE request time to complete before teardown.
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2];
        while (host.tasks.count && [deadline timeIntervalSinceNow] > 0) [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        [host.network invalidateAndCancel];
        [host.tasks removeAllObjects];
        for (NSTimer *timer in host.timers.allValues) [timer invalidate];
        quill_destroy(host.quill);
        host.quill = NULL;
        return passed ? 0 : 1;
    }
}
