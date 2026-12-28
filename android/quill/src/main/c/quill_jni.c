#include <jni.h>
#include <stdint.h>

#include "quill.h"

static jbyteArray copy_reply(JNIEnv *env, QuillBuffer reply) {
    jbyteArray output = NULL;
    if (reply.data != NULL && reply.len <= INT32_MAX) {
        output = (*env)->NewByteArray(env, (jsize)reply.len);
        if (output != NULL) {
            (*env)->SetByteArrayRegion(env, output, 0, (jsize)reply.len, (const jbyte *)reply.data);
        }
    }
    quill_buffer_free(reply);
    return output;
}

JNIEXPORT jstring JNICALL
Java_dev_quill_android_QuillNative_version(JNIEnv *env, jobject receiver) {
    (void)receiver;
    return (*env)->NewStringUTF(env, quill_version());
}

JNIEXPORT jlong JNICALL
Java_dev_quill_android_QuillNative_create(JNIEnv *env, jobject receiver) {
    (void)env;
    (void)receiver;
    return (jlong)(intptr_t)quill_create();
}

JNIEXPORT jbyteArray JNICALL
Java_dev_quill_android_QuillNative_execute(
    JNIEnv *env, jobject receiver, jlong handle, jbyteArray command
) {
    (void)receiver;
    jsize length = (*env)->GetArrayLength(env, command);
    jbyte *input = (*env)->GetByteArrayElements(env, command, NULL);
    if (input == NULL) {
        return NULL;
    }

    QuillBuffer reply = quill_execute(
        (QuillHandle *)(intptr_t)handle, (const uint8_t *)input, (size_t)length
    );
    (*env)->ReleaseByteArrayElements(env, command, input, JNI_ABORT);
    return copy_reply(env, reply);
}

JNIEXPORT jbyteArray JNICALL
Java_dev_quill_android_QuillNative_httpData(
    JNIEnv *env, jobject receiver, jlong handle, jbyteArray operation_id, jbyteArray data
) {
    (void)receiver;
    jsize id_length = (*env)->GetArrayLength(env, operation_id);
    jsize data_length = (*env)->GetArrayLength(env, data);
    jbyte *id_bytes = (*env)->GetByteArrayElements(env, operation_id, NULL);
    if (id_bytes == NULL) {
        return NULL;
    }
    jbyte *data_bytes = (*env)->GetByteArrayElements(env, data, NULL);
    if (data_bytes == NULL) {
        (*env)->ReleaseByteArrayElements(env, operation_id, id_bytes, JNI_ABORT);
        return NULL;
    }

    QuillBuffer reply = quill_http_data(
        (QuillHandle *)(intptr_t)handle,
        (const uint8_t *)id_bytes, (size_t)id_length,
        (const uint8_t *)data_bytes, (size_t)data_length
    );
    (*env)->ReleaseByteArrayElements(env, data, data_bytes, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, operation_id, id_bytes, JNI_ABORT);
    return copy_reply(env, reply);
}

JNIEXPORT void JNICALL
Java_dev_quill_android_QuillNative_destroy(JNIEnv *env, jobject receiver, jlong handle) {
    (void)env;
    (void)receiver;
    quill_destroy((QuillHandle *)(intptr_t)handle);
}
