plugins {
    // AGP 8.13 is the newest line that still builds with build-tools 35.0.0
    // (AGP 9.x requires build-tools >= 36.0.0, which the lean toolchain does not install).
    id("com.android.application") version "8.13.2" apply false
    id("org.jetbrains.kotlin.android") version "2.5.0" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.5.0" apply false
}
