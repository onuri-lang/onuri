// RFC-0011 B6-1: a library whose class loader is collected (HotSpot then
// unloads it) and that a new class loader loads again still runs. `Echo`
// loads this class through a fresh `URLClassLoader` each time; it is not on
// the application class path.
package dev.onuri.jni;

public final class Reload {
    static {
        System.loadLibrary("onuri_jni_reload");
    }

    public static native int ping();
}
