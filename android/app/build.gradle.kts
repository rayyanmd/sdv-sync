import javax.inject.Inject
import org.gradle.process.ExecOperations
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "dev.sdvsync"
    compileSdk = 35
    buildToolsVersion = "35.0.0"
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "dev.sdvsync"
        minSdk = 30
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk {
            // Rust is built for aarch64-linux-android only; this also drops JNA's other ABIs.
            abiFilters += "arm64-v8a"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

/**
 * Builds the Rust core for arm64-v8a into jniLibs with cargo-ndk, then generates the
 * Kotlin bindings (package `uniffi.sdv_sync_core`) from the built library.
 * [features] are Cargo features of `sdv_sync_core` (debug builds add `fake`).
 */
abstract class CargoBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Internal
    abstract val workspaceDir: DirectoryProperty

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val rustSources: ConfigurableFileCollection

    @get:Input
    abstract val ndkDir: Property<String>

    @get:Input
    abstract val cargo: Property<String>

    @get:Input
    abstract val features: ListProperty<String>

    @get:OutputDirectory
    abstract val jniLibsDir: DirectoryProperty

    @get:OutputDirectory
    abstract val bindingsDir: DirectoryProperty

    @TaskAction
    fun build() {
        val root = workspaceDir.get().asFile
        val env = mapOf("ANDROID_NDK_HOME" to ndkDir.get())
        val featureArgs = features.get().takeIf { it.isNotEmpty() }?.let { listOf("--features", it.joinToString(",")) }.orEmpty()
        jniLibsDir.get().asFile.deleteRecursively()
        exec.exec {
            workingDir = root
            environment(env)
            commandLine(
                listOf(
                    cargo.get(), "ndk", "-t", "arm64-v8a", "-o", jniLibsDir.get().asFile.absolutePath,
                    "build", "--release", "-p", "sdv_sync_core",
                ) + featureArgs,
            )
        }
        val lib = jniLibsDir.get().file("arm64-v8a/libsdv_sync_core.so").asFile
        val out = bindingsDir.get().asFile
        out.deleteRecursively()
        exec.exec {
            workingDir = root
            commandLine(
                cargo.get(), "run", "-p", "sdv_sync_core", "--features", "bindgen",
                "--bin", "uniffi-bindgen", "--",
                "generate", "--library", lib.absolutePath,
                "--language", "kotlin", "--out-dir", out.absolutePath,
            )
        }
    }
}

val rustWorkspace = rootProject.layout.projectDirectory.dir("..")

/**
 * One Rust build per variant, wired in as that variant's generated jniLibs and Kotlin
 * sources. Only debug builds (and so androidTest) get feature `fake`, which exports
 * `FakeSteamCloud` and `SyncEngine.withFakeCloud`; release builds never contain them.
 */
androidComponents {
    onVariants { variant ->
        val cargoBuild = tasks.register<CargoBuild>("cargoBuild${variant.name.replaceFirstChar { it.uppercase() }}") {
            group = "build"
            description = "Builds sdv_sync_core for arm64-v8a and generates its Kotlin bindings (${variant.name})."
            workspaceDir.set(rustWorkspace)
            rustSources.from(
                rustWorkspace.file("Cargo.toml"),
                rustWorkspace.file("Cargo.lock"),
                rustWorkspace.file("core/Cargo.toml"),
                rustWorkspace.dir("core/src"),
            )
            ndkDir.set(androidComponents.sdkComponents.ndkDirectory.map { it.asFile.absolutePath })
            val homeCargo = File(System.getProperty("user.home"), ".cargo/bin/cargo")
            cargo.set(if (homeCargo.canExecute()) homeCargo.absolutePath else "cargo")
            features.set(if (variant.buildType == "debug") listOf("fake") else emptyList())
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoBuild, CargoBuild::jniLibsDir)
        // `java`, not `kotlin`: Kotlin compilation picks up generated java dirs but not AGP's kotlin ones.
        variant.sources.java?.addGeneratedSourceDirectory(cargoBuild, CargoBuild::bindingsDir)
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.06.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.documentfile:documentfile:1.0.1")
    implementation("net.java.dev.jna:jna:5.14.0@aar")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.2")

    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("junit:junit:4.13.2")
}
