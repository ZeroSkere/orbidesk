import SwiftUI

/// Synchronized 1:1 with `design/tokens.json` and `DESIGN_SYSTEM.md`.
public enum OrbideskTokens {
    public static let bgCanvas = Color(red: 0x0B / 255, green: 0x0D / 255, blue: 0x11 / 255)
    public static let bgSubtle = Color(red: 0x12 / 255, green: 0x15 / 255, blue: 0x1C / 255)
    public static let bgElevated = Color(red: 0x1A / 255, green: 0x1E / 255, blue: 0x27 / 255)
    public static let borderSubtle = Color(red: 0x26 / 255, green: 0x2B / 255, blue: 0x36 / 255)

    public static let textPrimary = Color(red: 0xF2 / 255, green: 0xF4 / 255, blue: 0xF8 / 255)
    public static let textSecondary = Color(red: 0xA1 / 255, green: 0xAA / 255, blue: 0xB8 / 255)

    public static let accent = Color(red: 0x3B / 255, green: 0x82 / 255, blue: 0xF6 / 255)
    public static let statusSuccess = Color(red: 0x22 / 255, green: 0xC5 / 255, blue: 0x5E / 255)
    public static let statusWarning = Color(red: 0xF5 / 255, green: 0x9E / 255, blue: 0x0B / 255)
    public static let statusError = Color(red: 0xEF / 255, green: 0x44 / 255, blue: 0x44 / 255)

    public static let radiusSm: CGFloat = 6
    public static let radiusMd: CGFloat = 8
    public static let radiusLg: CGFloat = 12
}
