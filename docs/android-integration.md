# Android AAR 接入

Quill v0.5.0 的 Android 包名为 `quill-v0.5.0-android.aar`。它包含 Kotlin 接口和 `jni/arm64-v8a/libquill_jni.so`，最低要求 Android 7.0（API 24）。使用 Kotlin 的宿主由 Kotlin Gradle 插件提供标准库。Java 宿主通过本地文件依赖接入时，需要显式声明 `org.jetbrains.kotlin:kotlin-stdlib:2.2.21`。

## 在应用中使用

从 GitHub Release 获取 AAR，或者从下文的构建命令取得同名文件。将它放入应用模块的 `libs/`，在 `build.gradle.kts` 添加依赖并声明 ABI。

```kotlin
android {
    defaultConfig {
        ndk.abiFilters.add("arm64-v8a")
    }
}

dependencies {
    implementation(files("libs/quill-v0.5.0-android.aar"))
}
```

```kotlin
import dev.quill.android.QuillRuntime
import org.json.JSONObject

QuillRuntime().use { quill ->
    val bytes = quill.execute("""{"type":"status"}""".encodeToByteArray())
    val reply = JSONObject(bytes.decodeToString())
    check(reply.getBoolean("ok"))
    println(reply.getJSONObject("data"))
}
```

`QuillRuntime.version()` 返回实际加载的 Rust 核心版本。每个 `QuillRuntime` 拥有一个原生会话及其运行状态。同一实例的所有调用（包括关闭）由宿主串行调度。JNI 复制 Quill 的响应并释放 Rust 缓冲区，返回的 `ByteArray` 可由宿主保留。

```text
Android 宿主 → QuillRuntime → JNI → Quill C ABI → Rust Runtime
Android 宿主 ← UTF-8 JSON 响应与动作 ←───────────┘
```

宿主发送 `session_begin` 和 `start` 后，执行返回的 `generate`、`execute_tool` 或 `http` 动作，并按操作 ID 回传结果。MCP HTTP 响应的原始字节分片可直接传给 `httpData(operationId, bytes)`。宿主负责网络、模型、工具、计时和会话快照存储。完整轮次的动作处理可参考 [Objective-C 示例](../examples/objc_host.m)。

## 构建和真机验收

在 macOS 或 Linux 上准备 Rust stable、JDK 17、Android SDK Platform 36、Build Tools 36.0.0 和 NDK r27c（`27.2.12479018`）。用 `ANDROID_HOME` 或 `android/local.properties` 指定 SDK。NDK 默认从 SDK 下的 `ndk/27.2.12479018` 读取，也可设置 `ANDROID_NDK_HOME`。

```sh
rustup target add aarch64-linux-android
./scripts/package-android-release.sh v0.5.0
aar="$PWD/target/release-assets/v0.5.0/quill-v0.5.0-android.aar"
./android/gradlew -p android :smoke:assembleRelease "-PquillAar=$aar"
adb install -r android/smoke/build/outputs/apk/release/smoke-release.apk
adb shell am instrument -w -e version 0.5.0 \
  dev.quill.android.smoke/.QuillSmokeInstrumentation
```

打包时检查共享库的每个 ELF `LOAD` 段均按 16 KB 对齐。宿主打包 APK 后也可用 `zipalign -c -P 16 -v 4` 检查 APK 中的原生库。 [Android 16 KB 兼容指南](https://developer.android.com/guide/practices/page-sizes)

独立验收 APK 直接依赖发布 AAR，并启用 R8 验证 JNI 保留规则。验收覆盖版本、UTF-8、模拟模型和工具回调、流式动作、取消、历史提交与原生资源释放。GitHub CI 构建 AAR 和验收 APK。版本标签触发的发布草稿会附上 AAR 与两个 Apple 包。

## v0.5.0 验证记录

独立验收 APK 和接入同一份发布 AAR 的 NaviLink 均通过 Android 16 arm64 真机测试。NaviLink 在真机上运行离线自检和模拟 DeepSeek 流，验证增量草稿、两次追问、取消后忽略迟到回调、工具返回 25 分钟和历史提交。NaviLink APK 的共享库与 AAR 内的文件逐字节一致。

真机使用 4 KB 内存页。16 KB 兼容性验证覆盖 AAR 中共享库的 ELF 加载段和宿主 APK 对齐。
