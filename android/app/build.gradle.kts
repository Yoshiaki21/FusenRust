import java.util.Properties
import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// ---------------------------------------------------------------------------
// Rust（fusen-ffi）のビルドと UniFFI の Kotlin バインディングの生成
// ---------------------------------------------------------------------------

/// リポジトリのルート（Cargo のワークスペース。target/ もここのものを共用する）
val repoRoot: File = rootDir.parentFile

/// 作る ABI。実機は arm64-v8a。エミュレーター用に x86_64 も作るときは -PrustAbis=arm64-v8a,x86_64
val rustAbis: List<String> =
    (findProperty("rustAbis") as String? ?: "arm64-v8a").split(",").map { it.trim() }

/// cargo-ndk で fusen-ffi を作り、jniLibs に置く。
/// デバッグ版でも release で作る（debug の .so はデバッグ情報で 200 MB を超え、無線での転送が遅いため）
abstract class CargoNdkTask : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations

    @get:Input abstract val abis: ListProperty<String>

    @get:Internal abstract val workspace: DirectoryProperty

    @get:OutputDirectory abstract val jniLibs: DirectoryProperty

    init {
        // Rust のソースの変化は cargo 自身が判断するので、毎回呼ぶ（変わっていなければすぐ終わる）
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun run() {
        val args = mutableListOf("ndk")
        abis.get().forEach { args += listOf("-t", it) }
        args += listOf(
            "--platform", "31",
            "-o", jniLibs.get().asFile.absolutePath,
            "build", "--release", "-p", "fusen-ffi", "--lib",
        )
        exec.exec {
            workingDir = workspace.get().asFile
            executable = "cargo"
            args(args)
        }
    }
}

/// 作った .so から UniFFI の Kotlin バインディングを生成する（build/ の下。コミットしない）
abstract class UniffiBindgenTask : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations

    @get:Internal abstract val workspace: DirectoryProperty

    @get:InputFile abstract val library: RegularFileProperty

    @get:OutputDirectory abstract val outDir: DirectoryProperty

    @TaskAction
    fun run() {
        outDir.get().asFile.deleteRecursively()
        exec.exec {
            workingDir = workspace.get().asFile
            executable = "cargo"
            args(
                "run", "-q", "-p", "fusen-ffi", "--bin", "uniffi-bindgen", "--",
                "generate", "--library", library.get().asFile.absolutePath,
                "--language", "kotlin", "--no-format",
                "--out-dir", outDir.get().asFile.absolutePath,
            )
        }
    }
}

val jniLibsDir = layout.projectDirectory.dir("src/main/jniLibs")

val cargoNdk = tasks.register<CargoNdkTask>("cargoNdk") {
    abis.set(rustAbis)
    workspace.set(repoRoot)
    jniLibs.set(jniLibsDir)
}

val uniffiBindgen = tasks.register<UniffiBindgenTask>("uniffiBindgen") {
    dependsOn(cargoNdk)
    workspace.set(repoRoot)
    library.set(jniLibsDir.file("${rustAbis.first()}/libfusen_ffi.so"))
    outDir.set(layout.buildDirectory.dir("generated/uniffi"))
}

// ---------------------------------------------------------------------------
// 署名: ユーザーの個人用の鍵（コンテナを作り直しても実機に上書きインストールできるように）。
// 環境変数 ANDROID_SIGNING_PROPERTIES が指す keystore.properties を読む。
// なければ Android の既定のデバッグ用の鍵にする（ビルドを止めない）。鍵・パスワードはログに出さない
// ---------------------------------------------------------------------------

val signingProps: Properties? =
    System.getenv("ANDROID_SIGNING_PROPERTIES")
        ?.let { File(it) }
        ?.takeIf { it.isFile }
        ?.let { f -> Properties().apply { f.inputStream().use { load(it) } } }

android {
    namespace = "com.gskraft.fusen"
    // Compose（BOM 2026.12.00）が 37.1 以上を要求するので、小数の API レベルまで指定する
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "com.gskraft.fusen"
        minSdk = 31
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        // Rust の .so を作る ABI だけを入れる（JNA の他の ABI の .so を入れない）
        ndk { abiFilters += rustAbis }
    }

    signingConfigs {
        if (signingProps != null) {
            create("personal") {
                val storePath = signingProps.getProperty("storeFile")
                // 相対パスは keystore.properties のあるフォルダから
                storeFile = File(storePath).let {
                    if (it.isAbsolute) it
                    else File(File(System.getenv("ANDROID_SIGNING_PROPERTIES")).parentFile, storePath)
                }
                storePassword = signingProps.getProperty("storePassword")
                keyAlias = signingProps.getProperty("keyAlias")
                keyPassword = signingProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        val personal = signingConfigs.findByName("personal")
        debug {
            if (personal != null) signingConfig = personal
        }
        release {
            isMinifyEnabled = false
            signingConfig = personal ?: signingConfigs.getByName("debug")
        }
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }

    lint {
        // 対象は Pixel（arm64）だけで ChromeOS は考えない（docs/android-spec.md 3 章）
        disable += "ChromeOsAbiSupport"
    }

    packaging {
        jniLibs {
            // .so を圧縮せず置く（起動時に展開しない）
            useLegacyPackaging = false
        }
    }
}

androidComponents {
    onVariants { variant ->
        variant.sources.kotlin?.addGeneratedSourceDirectory(uniffiBindgen, UniffiBindgenTask::outDir)
    }
}

// .so は jniLibs に置くので、どのビルドでも先に作る
tasks.named("preBuild") { dependsOn(cargoNdk) }

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.androidx.work.runtime)
    // UniFFI のバインディングが使う（aar 版は Android 用の libjnidispatch.so を含む）
    implementation("${libs.jna.get()}@aar")
    debugImplementation(libs.compose.ui.tooling)
    testImplementation(libs.junit)
}
