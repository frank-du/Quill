#ifndef QUILL_H
#define QUILL_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Quill owns this state. Calls on one handle, including destroy, must be
 * serialized on the host's queue. Separate handles may run independently. */
typedef struct QuillHandle QuillHandle;

/* UTF-8 JSON bytes, not NUL-terminated. Copy or decode before freeing.
 * Release each returned buffer exactly once with quill_buffer_free. */
typedef struct QuillBuffer {
    uint8_t *data;
    size_t len;
} QuillBuffer;

const char *quill_version(void);
QuillHandle *quill_create(void);
void quill_destroy(QuillHandle *handle);

/* Input memory is borrowed for this call only. All actions are returned in
 * order; the host executes or schedules them after the call returns. */
QuillBuffer quill_execute(QuillHandle *handle, const uint8_t *data, size_t len);

/* Deliver raw HTTP response bytes (including split UTF-8/SSE). The ID is the
 * UTF-8 operationId from an earlier http action. */
QuillBuffer quill_http_data(QuillHandle *handle,
                            const uint8_t *id, size_t id_len,
                            const uint8_t *data, size_t len);

void quill_buffer_free(QuillBuffer buffer);

#ifdef __cplusplus
}
#endif
#endif
