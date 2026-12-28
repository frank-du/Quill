import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

val nativeOutput = layout.buildDirectory.dir("generated/quill/jniLibs")
val sdkDirectory = androidComponents.sdkComponents.sdkDirectory
val nativeScript = rootProject.file("../scripts/build-android-native.sh")

android {
    namespace = "dev.quill.android"
    compileSdk = 36
    buildToolsVersion = "36.0.0"

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets.getByName("main").jniLibs.srcDir(nativeOutput)
    packaging.jniLibs.keepDebugSymbols.add("**/libquill_jni.so")
}

kotlin {
    compilerOptions.jvmTarget.set(JvmTarget.JVM_17)
}

val buildQuillNative by tasks.registering(Exec::class) {
    // Cargo tracks Rust inputs and toolchain changes outside this Gradle project.
    doFirst {
        commandLine(
            nativeScript.absolutePath,
            sdkDirectory.get().asFile.absolutePath,
            nativeOutput.get().asFile.absolutePath,
        )
    }
}

tasks.named("preBuild") {
    dependsOn(buildQuillNative)
}
