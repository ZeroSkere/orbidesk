# Preserve UniFFI / JNI entry points for liborbidesk_mobile_ffi.so
-keep class dev.orbidesk.core.** { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}
