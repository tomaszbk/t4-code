// Lo que Blood le pide a Java. Los toques y el texto llegan por BloodView, sin pasar por acá.
#include <jni.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>

static JavaVM *g_vm;
static jclass g_clase;
static jmethodID g_pedir;

// Dónde están las cajas que comparten el hilo de la pantalla y el de la red.
static _Atomic uint64_t g_cajas[2];

void t4_caja_poner(uint32_t cual, uint64_t caja) { atomic_store(&g_cajas[cual & 1], caja); }

uint64_t t4_caja(uint32_t cual) { return atomic_load(&g_cajas[cual & 1]); }

// La llama Nativo.java antes que nada: ahí todavía se encuentran las clases de la app.
void t4_preparar(uint64_t env_, uint64_t clase) {
    JNIEnv *env = (JNIEnv *)(uintptr_t)env_;
    (*env)->GetJavaVM(env, &g_vm);
    g_clase = (*env)->NewGlobalRef(env, (jclass)(uintptr_t)clase);
    g_pedir = (*env)->GetStaticMethodID(env, g_clase, "pedir", "(I[B)V");
}

// Solo desde hilos que creó Java: el de la pantalla y el de la red.
void t4_pedir(int32_t que, const uint8_t *p, size_t n) {
    JNIEnv *env = NULL;
    if (g_vm == NULL || (*g_vm)->GetEnv(g_vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) return;
    jbyteArray b = (*env)->NewByteArray(env, (jsize)n);
    if (b == NULL) return;
    if (n > 0) (*env)->SetByteArrayRegion(env, b, 0, (jsize)n, (const jbyte *)p);
    (*env)->CallStaticVoidMethod(env, g_clase, g_pedir, que, b);
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    (*env)->DeleteLocalRef(env, b);
}
