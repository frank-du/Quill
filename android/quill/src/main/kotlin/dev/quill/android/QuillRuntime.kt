package dev.quill.android

/**
 * Owns one Quill runtime and session. Serialize calls on this instance, including [close].
 * The host executes returned actions and sends their results as subsequent commands.
 */
class QuillRuntime : AutoCloseable {
    private var handle = QuillNative.create().also {
        check(it != 0L) { "Could not create a Quill runtime" }
    }

    /** Sends a UTF-8 JSON command and returns the UTF-8 JSON reply, including any protocol errors. */
    fun execute(command: ByteArray): ByteArray {
        check(handle != 0L) { "Quill runtime is closed" }
        return checkNotNull(QuillNative.execute(handle, command)) { "Could not read the Quill reply" }
    }

    /** Delivers a raw HTTP response chunk for an operation previously returned by Quill. */
    fun httpData(operationId: String, data: ByteArray): ByteArray {
        check(handle != 0L) { "Quill runtime is closed" }
        return checkNotNull(QuillNative.httpData(handle, operationId.encodeToByteArray(), data)) {
            "Could not read the Quill reply"
        }
    }

    /** Releases the native state. Subsequent calls to close are safe. */
    override fun close() {
        if (handle != 0L) {
            QuillNative.destroy(handle)
            handle = 0L
        }
    }

    companion object {
        /** The version of the Quill core loaded from this AAR. */
        @JvmStatic
        fun version(): String = QuillNative.version()
    }
}

private object QuillNative {
    init {
        System.loadLibrary("quill_jni")
    }

    external fun version(): String
    external fun create(): Long
    external fun execute(handle: Long, command: ByteArray): ByteArray?
    external fun httpData(handle: Long, operationId: ByteArray, data: ByteArray): ByteArray?
    external fun destroy(handle: Long)
}
