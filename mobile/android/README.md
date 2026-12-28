# Orbidesk Native Android App (Kotlin + Jetpack Compose + MediaCodec)

Native Material 3 Android client powered by the shared 100% safe Rust core (`crates/orbidesk-mobile-ffi`).

## Architecture
- **UI:** Jetpack Compose + Material 3 mapped directly from [`design/tokens.json`](../../design/tokens.json).
- **Video:** Zero-copy hardware H.264 decoding via `MediaCodec` (`video/avc`) rendering straight to a dedicated `SurfaceView`.
- **Audio:** Low-latency `AudioTrack` (`PERFORMANCE_MODE_LOW_LATENCY`) for remote loopback PCM audio.
- **Security:** `AndroidKeyStore` + `BiometricPrompt` for Ed25519 identity & saved IT credentials; `Noise_XX` E2EE + automatic key rotation every 5 min / 64 MiB.
- **Background:** `ForegroundService` keeps active E2EE sessions alive when switching apps, with a 1-tap Disconnect notification action.

## Build Native Rust Core (`cargo-ndk`)
```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 \
  -o mobile/android/app/src/main/jniLibs \
  build --release -p orbidesk-mobile-ffi
```
