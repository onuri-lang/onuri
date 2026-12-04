// RFC-0011 Android step 3: a Java declaration that differs from the Onuri
// signature makes `System.loadLibrary` throw. `libonuri_jni_bad.so` binds
// `Bad.echo` as `(Ljava/lang/String;)I` (its Onuri result is `i32`), so the
// generated `JNI_OnLoad` finds no such method and the load fails with the
// `NoSuchMethodError`; nothing stays bound.
package dev.onuri.jni;

final class Bad {
    static native String echo(String s);
}
