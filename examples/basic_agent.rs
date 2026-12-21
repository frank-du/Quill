use quill::{Action, Harness, MessageContent, ModelReply, Session, ToolCall, ToolDescriptor};
use serde_json::json;
use std::collections::VecDeque;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tool = ToolDescriptor::strings(
        "route_minutes",
        "Look up a route duration",
        [("route".into(), "route name".into())].into(),
    );
    let mut harness = Harness::new(vec![tool])?;
    let mut session = Session::new();
    for input in ["How long to the viewpoint?", "Where were we going?"] {
        let mut request = session.begin(input)?;
        request.tool_names = vec!["route_minutes".into()];
        let mut actions: VecDeque<_> = harness.start(request)?.into();
        while let Some(action) = actions.pop_front() {
            match action {
                Action::Generate {
                    operation_id,
                    request,
                } => {
                    // Simulated model: choose a tool for the first question, use
                    // its actual result, then answer the follow-up from history.
                    let reply = match &request.messages.last().unwrap().content {
                        MessageContent::Tool { data, .. } => ModelReply::answer(format!(
                            "The route takes {} minutes.",
                            data["minutes"]
                        )),
                        _ if request.messages.len() > 1 => ModelReply::answer("The viewpoint."),
                        _ => ModelReply::call(ToolCall {
                            tool_call_id: "route-1".into(),
                            name: "route_minutes".into(),
                            arguments: json!({"route":"viewpoint"}).as_object().unwrap().clone(),
                        }),
                    };
                    actions.extend(harness.model_completed(&operation_id, Ok(reply)));
                }
                Action::ExecuteTool {
                    operation_id, call, ..
                } => {
                    println!("Tool: {} {}", call.name, json!(call.arguments));
                    actions.extend(harness.tool_completed(
                        &operation_id,
                        Ok(json!({"minutes":25}).as_object().unwrap().clone()),
                    ));
                }
                Action::TurnFinished {
                    result: Some(result),
                    ..
                } => {
                    println!("Answer: {}", result.answer);
                    session.commit(result)?;
                }
                Action::TurnFinished {
                    error: Some(error), ..
                } => return Err(error.into()),
                _ => {}
            }
        }
    }
    Ok(())
}
