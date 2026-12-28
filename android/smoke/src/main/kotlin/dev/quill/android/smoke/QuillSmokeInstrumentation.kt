package dev.quill.android.smoke

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import dev.quill.android.QuillRuntime
import org.json.JSONArray
import org.json.JSONObject

class QuillSmokeInstrumentation : Instrumentation() {
    private var version: String? = null

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        version = arguments?.getString("version")
        start()
    }

    override fun onStart() {
        try {
            val actualVersion = QuillRuntime.version()
            check(actualVersion == version) { "Expected Quill $version, got $actualVersion" }
            exerciseRuntime()
            report(Activity.RESULT_OK, "PASS Quill $actualVersion AAR smoke test")
        } catch (error: Throwable) {
            report(Activity.RESULT_CANCELED, error.stackTraceToString())
        }
    }

    private fun report(result: Int, message: String) {
        finish(result, Bundle().apply { putString("stream", "\n$message\n") })
    }

    private fun exerciseRuntime() {
        val runtime = QuillRuntime()
        runtime.use {
            val question = "How many minutes? 路线 🧭"
            it.command("replace_tools", "tools" to JSONArray().put(JSONObject()
                .put("name", "lookup")
                .put("description", "Find a duration")
                .put("parameters", JSONObject().put("type", "object"))))
            val request = it.command("session_begin", "input" to question).getJSONObject("data")
                .put("toolNames", JSONArray().put("lookup"))
            val generate = it.command("start", "request" to request).action("generate")
            val toolCall = JSONObject().put("toolCallId", "lookup-1").put("name", "lookup")
                .put("arguments", JSONObject())
            val tool = it.command("model_completed", "operationId" to generate.getString("operationId"),
                "reply" to JSONObject().put("text", "").put("toolCall", toolCall)).action("execute_tool")
            val followUp = it.command("tool_completed", "operationId" to tool.getString("operationId"),
                "data" to JSONObject().put("minutes", 25)).action("generate")
            val operationId = followUp.getString("operationId")
            val messages = followUp.getJSONObject("request").getJSONArray("messages")
            check(messages.getJSONObject(0).getString("text") == question)
            check(messages.getJSONObject(2).getJSONObject("data").getInt("minutes") == 25)
            it.command("model_partial", "operationId" to operationId, "text" to "25")
                .action("partial").also { draft -> check(draft.getString("text") == "25") }
            val finished = it.command("model_completed", "operationId" to operationId,
                "reply" to JSONObject().put("text", "25 minutes")).action("turn_finished")
            it.command("session_commit", "result" to finished.getJSONObject("result"))

            val next = it.command("session_begin", "input" to "Cancel me").getJSONObject("data")
            val pending = it.command("start", "request" to next).action("generate")
            val cancelled = it.command("cancel", "runId" to next.getString("turnId")).action("turn_finished")
            check(cancelled.getJSONObject("error").getString("kind") == "cancelled")
            it.command("session_discard", "turnId" to next.getString("turnId"))
            val late = it.command("model_completed", "operationId" to pending.getString("operationId"),
                "reply" to JSONObject().put("text", "late"))
            check(late.getJSONArray("actions").length() == 0)
            val history = it.command("session_snapshot").getJSONObject("data").getJSONArray("history")
            check(history.length() == 4 && history.getJSONObject(3).getString("text") == "25 minutes")
            val staleHttp = JSONObject(it.httpData("stale", byteArrayOf(-1)).decodeToString())
            check(staleHttp.getBoolean("ok") && staleHttp.getJSONArray("actions").length() == 0)
            check(!JSONObject(it.execute(byteArrayOf()).decodeToString()).getBoolean("ok"))
        }
        runtime.close()
        check(runCatching { runtime.execute(byteArrayOf()) }.exceptionOrNull() is IllegalStateException)
    }

    private fun QuillRuntime.command(type: String, vararg fields: Pair<String, Any>): JSONObject {
        val command = JSONObject().put("type", type)
        fields.forEach { (name, value) -> command.put(name, value) }
        return JSONObject(execute(command.toString().encodeToByteArray()).decodeToString()).also {
            check(it.getBoolean("ok")) { it.getJSONObject("error").toString() }
        }
    }

    private fun JSONObject.action(type: String): JSONObject {
        val actions = getJSONArray("actions")
        return (0 until actions.length()).map(actions::getJSONObject).first { it.getString("type") == type }
    }
}
