// Criterion 1c (ADR-0010) on a real JVM: `cg-a64/tests/jni_roundtrip.rs`
// (`jvm_round_trip`, with ONURI_JNI_JVM=1) builds libonuri_jni.so from
// `cg-a64/tests/jni/echo.onu`, writes the corpus file and runs this class
// with -Xcheck:jni. Each corpus line is `S` (the same text must come back)
// or `T` (IllegalArgumentException with the library's exact message: a
// lone surrogate or a string longer than the library's buffer), then the
// string's UTF-16 units in hex. The
// natives are bound by the generated `JNI_OnLoad` with `RegisterNatives`
// (RFC-0011 4.5, ADR-0031). Then: a library whose Java declaration differs
// must fail to load (`Bad`), and a library whose class loader was collected
// must load again and run (`Reload`, the second argument is its class
// directory).
package dev.onuri.jni;

import java.lang.ref.WeakReference;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.List;

public final class Echo {
    static {
        System.loadLibrary("onuri_jni");
    }

    static native boolean loaded();

    static native String echo(String s);

    public static void main(String[] args) throws Exception {
        List<String> lines = Files.readAllLines(Paths.get(args[0]));
        int failed = 0;
        int n = 0;
        if (!loaded()) {
            System.out.println("FAIL JNI_OnLoad did not run");
            failed++;
        }
        if (echo(null) != null) {
            System.out.println("FAIL echo(null) is not null");
            failed++;
        }
        for (String line : lines) {
            if (line.isEmpty()) {
                continue;
            }
            n++;
            String[] f = line.split(" ");
            StringBuilder b = new StringBuilder();
            for (int i = 1; i < f.length; i++) {
                b.append((char) Integer.parseInt(f[i], 16));
            }
            String s = b.toString();
            String why = null;
            try {
                String r = echo(s);
                if (f[0].equals("T")) {
                    why = "no exception";
                } else if (r == null) {
                    why = "null";
                } else if (r == s) {
                    why = "the argument itself, not a new string";
                } else if (!r.equals(s)) {
                    why = "different text";
                }
            } catch (IllegalArgumentException e) {
                if (!f[0].equals("T")) {
                    why = "unexpected " + e;
                } else {
                    // The exact message (issue #185): the library tests the
                    // length before it reads the units, so a string past
                    // its 1024-unit buffer is refused for its length
                    // whatever it holds; any other `T` line is a lone
                    // surrogate.
                    String want = s.length() > 1024
                            ? "onuri: string longer than 1024 UTF-16 units"
                            : "onuri: lone surrogate (not text)";
                    if (!want.equals(e.getMessage())) {
                        why = "wrong message " + e.getMessage();
                    }
                }
            }
            if (why != null) {
                System.out.println("FAIL case " + n + " (" + line.substring(0, Math.min(40, line.length())) + "): " + why);
                failed++;
            }
        }
        // Java may call a native method on any thread, at once (RFC-0011
        // section 4.8): the same strings from four threads besides main.
        List<String> same = new java.util.ArrayList<>();
        for (String line : lines) {
            if (line.startsWith("S")) {
                StringBuilder b = new StringBuilder();
                String[] f = line.split(" ");
                for (int i = 1; i < f.length; i++) {
                    b.append((char) Integer.parseInt(f[i], 16));
                }
                same.add(b.toString());
            }
        }
        int[] bad = new int[1];
        Thread[] ts = new Thread[4];
        for (int t = 0; t < ts.length; t++) {
            ts[t] = new Thread(() -> {
                for (int k = 0; k < 200; k++) {
                    for (String s : same) {
                        if (!s.equals(echo(s))) {
                            synchronized (bad) {
                                bad[0]++;
                            }
                        }
                    }
                }
            });
            ts[t].start();
        }
        for (Thread t : ts) {
            t.join();
        }
        if (bad[0] != 0) {
            System.out.println("FAIL " + bad[0] + " wrong results from other threads");
            failed++;
        }
        // A Java declaration that differs: the load fails, nothing is bound.
        try {
            System.loadLibrary("onuri_jni_bad");
            System.out.println("FAIL libonuri_jni_bad loaded");
            failed++;
        } catch (NoSuchMethodError e) {
            // expected: the generated JNI_OnLoad's GetStaticMethodID found no
            // `static native int echo(String)`.
        }
        try {
            Bad.echo("x");
            System.out.println("FAIL Bad.echo is bound");
            failed++;
        } catch (UnsatisfiedLinkError e) {
            // expected: no `Java_…` symbol, no registration.
        }
        // The library of a collected class loader, loaded again.
        if (args.length > 1) {
            Path dir = Paths.get(args[1]);
            WeakReference<ClassLoader> first = new WeakReference<>(null);
            int a = 0;
            {
                URLClassLoader l = new URLClassLoader(new URL[] {dir.toUri().toURL()}, Echo.class.getClassLoader());
                a = (int) Class.forName("dev.onuri.jni.Reload", true, l).getMethod("ping").invoke(null);
                first = new WeakReference<>(l);
                l.close();
            }
            int b = -1;
            for (int i = 0; i < 100 && b < 0; i++) {
                System.gc();
                Thread.sleep(100);
                if (first.get() != null) {
                    continue;
                }
                try {
                    URLClassLoader l = new URLClassLoader(new URL[] {dir.toUri().toURL()}, Echo.class.getClassLoader());
                    b = (int) Class.forName("dev.onuri.jni.Reload", true, l).getMethod("ping").invoke(null);
                } catch (java.lang.reflect.InvocationTargetException | ExceptionInInitializerError | UnsatisfiedLinkError e) {
                    // the first loader's library not unloaded yet
                }
            }
            if (a != 7 || b != 7) {
                System.out.println("FAIL reload: " + a + " then " + b);
                failed++;
            }
        }
        if (failed == 0) {
            System.out.println("onuri jni round trip: PASS " + n + " cases on " + System.getProperty("os.arch")
                    + " " + System.getProperty("java.vm.name") + " " + System.getProperty("java.version"));
        }
        System.exit(failed == 0 ? 0 : 1);
    }
}
