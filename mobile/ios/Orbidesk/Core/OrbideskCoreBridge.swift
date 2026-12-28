import AVFoundation
import Foundation
import LocalAuthentication
import VideoToolbox

public struct MobileSessionState: Identifiable, Sendable {
    public var id: String { sessionId }
    public let sessionId: String
    public let peerId: String
    public let displayName: String
    public let transportMode: String
    public let sasCode: String
    public let keyEpoch: UInt64
    public var fps: Float
    public var rttMs: Float
    public var localInputLocked: Bool
    public var monitorCount: Int
    public var selectedMonitor: Int
}

/// Hardware H.264 Annex-B decoder backed by Apple VideoToolbox (`VTDecompressionSession`)
/// for 60–120 Hz zero-copy rendering on iOS & iPadOS.
public final class VideoToolboxH264Decoder {
    private var formatDescription: CMVideoFormatDescription?
    private var session: VTDecompressionSession?

    public init() {}

    public func configure(sps: Data, pps: Data) {
        let paramSets: [Data] = [sps, pps]
        let sizes: [Int] = paramSets.map(\.count)
        sps.withUnsafeBytes { spsBuf in
            pps.withUnsafeBytes { ppsBuf in
                guard let spsPtr = spsBuf.baseAddress?.assumingMemoryBound(to: UInt8.self),
                      let ppsPtr = ppsBuf.baseAddress?.assumingMemoryBound(to: UInt8.self)
                else { return }
                var pointers: [UnsafePointer<UInt8>] = [spsPtr, ppsPtr]
                var desc: CMVideoFormatDescription?
                let status = CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault,
                    parameterSetCount: 2,
                    parameterSetPointers: &pointers,
                    parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4,
                    formatDescriptionOut: &desc
                )
                if status == noErr {
                    self.formatDescription = desc
                }
            }
        }
    }

    public func invalidate() {
        if let s = session {
            VTDecompressionSessionInvalidate(s)
            session = nil
        }
        formatDescription = nil
    }
}

/// Biometric Keychain gate (Face ID / Touch ID) for accessing saved IT credentials.
public enum OrbideskBiometrics {
    public static func authenticate(reason: String) async -> Bool {
        let ctx = LAContext()
        var err: NSError?
        guard ctx.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &err) else {
            return false
        }
        return (try? await ctx.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)) ?? false
    }
}

/// Swift protocol bound to `OrbideskCore.xcframework` (generated from `crates/orbidesk-mobile-ffi`).
public protocol OrbideskCoreBridge: AnyObject {
    func localPeerId() -> String
    func connect(target: String, profile: String, password: String?) async throws -> MobileSessionState
    func cancelConnect(attemptId: String) -> Bool
    func disconnect(sessionId: String) async
    func sendMouseMove(sessionId: String, xNorm: Float, yNorm: Float)
    func sendMouseButton(sessionId: String, button: String, pressed: Bool)
    func setCodecMode(sessionId: String, mode: String, maxWidth: UInt32)
    func selectMonitor(sessionId: String, index: UInt32)
    func setLocalInputLock(sessionId: String, enabled: Bool)
    func sendChat(sessionId: String, text: String)
    func rekeyNow(sessionId: String)
}
