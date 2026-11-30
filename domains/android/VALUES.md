# Android — VALUES

**Scope:** Android apps as ARM64 ELF shared libraries with NativeActivity; a small DEX only where the platform requires it (IME).
**Baseline language:** Kotlin.

## What we optimize (ranked)

1. Smooth UI: no dropped frames on the main thread
2. Correct lifecycle: no leaks or crashes on pause/resume/rotate/kill
3. App size and startup time
4. Platform reach: calling platform APIs without a wrapper language

## Hard constraints (veto basis)

| ID | Constraint | Check |
|---|---|---|
| A1 | C ABI FFI in both directions. Onuri code can call C-ABI functions and expose C-ABI callbacks (NativeActivity, JNI entry points). | L1 registers a callback through a C-ABI table in the interpreter's FFI mock |
| A2 | Frame budget. No language or runtime work on the UI thread may pause longer than 4 ms (a quarter of a 16 ms frame). | Interpreter trace of L1: no runtime-inserted pause > 4 ms equivalent (stage 1+: measured on device/emulator) |
| A3 | Event-loop friendly. The language supports callback/event-driven code on a single thread without forcing its own scheduler on that thread. | L1 runs inside a host-driven event loop |
| A4 | Lifecycle-safe resources. Resources tied to a lifecycle (surface, sensors) are released deterministically when the lifecycle ends. | L1 variant: destroy event releases the surface; no handle survives |
| A5 | Unicode text, including Korean input and rendering. | Conformance: Hangul composition strings round-trip |
| A6 | No startup tax. A program that uses no runtime features pays no runtime initialization cost at load. | Interpreter: zero runtime init steps before `onCreate` for L1 |
| A7 | Threads interoperate with platform threads; UI-thread-only APIs are type-checked as such. | Calling a UI-only API from a background task is a compile error |

## Preferences (no veto)

- Declarative UI as a domain extension (CONSTITUTION 4.6), not in the core
- Small binaries over maximum speed
- Shared types with server code (the server/app shared-types demo)

## Litmus programs

### L1 — One screen, touch changes color
Fill the screen with a color; each touch cycles to the next color; survive pause/resume.

| Stage | Pass criteria |
|---|---|
| 0 | Simulated event queue (create, resume, touch ×N, pause, resume, destroy); framebuffer log shows correct colors; A3, A4, A6 pass. The stage-0 host uses the `native_app_glue` pull loop; A1 (C-ABI callback tables) needs function pointers and is checked later |
| 1+ | DEX-less APK on emulator; frame timing and APK size vs Kotlin baseline recorded |

### L2 — Background work, UI update
A background task computes a value; the result is posted back to the UI thread and drawn.

| Stage | Pass criteria |
|---|---|
| 0 | Correct value drawn; direct UI call from background fails to compile (A7) |
| 1+ | On emulator, no ANR, no frame over budget |

## Red flags

- Stop-the-world GC on the UI thread
- A runtime that must start its own threads before `onCreate`
- FFI that needs a generated wrapper in another language
