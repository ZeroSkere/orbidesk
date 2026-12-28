# Orbidesk Native iOS / iPadOS App (Swift 6 + SwiftUI + VideoToolbox)

Native HIG-compliant iOS & iPadOS client powered by the shared 100% safe Rust core (`crates/orbidesk-mobile-ffi`).

## Architecture
- **UI:** SwiftUI (`TabView` on iPhone, `NavigationSplitView` on iPad) mapped 1:1 from [`design/tokens.json`](../../design/tokens.json).
- **Video:** Zero-copy hardware H.264 decoding via **VideoToolbox (`VTDecompressionSession`)** + **Metal / `AVSampleBufferDisplayLayer`** at 60–120 Hz ProMotion.
- **Audio:** Low-latency `AVAudioEngine` for remote loopback PCM audio.
- **Security:** Apple **Keychain** + **Face ID / Touch ID** (`LAContext` + `kSecAccessControlBiometryCurrentSet`) for Ed25519 identity & saved IT credentials; `Noise_XX` E2EE + automatic key rotation every 5 min / 64 MiB.

## Build XCFramework for Xcode
```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cargo build --release -p orbidesk-mobile-ffi --target aarch64-apple-ios
cargo build --release -p orbidesk-mobile-ffi --target aarch64-apple-ios-sim
xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/liborbidesk_mobile_ffi.a \
  -library target/aarch64-apple-ios-sim/release/liborbidesk_mobile_ffi.a \
  -output mobile/ios/Frameworks/OrbideskCore.xcframework
```
