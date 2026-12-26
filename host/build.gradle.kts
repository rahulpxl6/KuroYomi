import org.jetbrains.kotlin.gradle.dsl.JvmDefaultMode
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    kotlin("jvm") version "2.4.21"
    application
}

repositories {
    mavenCentral()
    maven("https://jitpack.io")
}

// Versions match or are binary-compatible with what keiyoushi extensions are compiled against (extensions-source/gradle/libs.versions.toml).
dependencies {
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json-okio:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-protobuf:1.11.0")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    implementation("com.squareup.okhttp3:okhttp-brotli:5.5.1")
    implementation("com.squareup.okhttp3:okhttp-zstd:5.5.1")
    implementation("org.jsoup:jsoup:1.24.1")
    // Android ships org.json and extensions use it (Comix calls JSONObject.quote).
    implementation("org.json:json:20261213")
    implementation("com.github.mihonapp:injekt:91edab2317")
    // QuickJS for extensions that run a site's JavaScript. Bundles the native library for macOS, Linux and Windows.
    implementation("io.github.dokar3:quickjs-kt-jvm:1.1.4")
    // WebP for BitmapFactory, which ImageIO can't read alone. Pure Java.
    implementation("com.twelvemonkeys.imageio:imageio-webp:3.15.3")
    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        // Enforce Java 17 stdlib API compatibility even when compiling on JDK 25 LTS.
        freeCompilerArgs.add("-Xjdk-release=17")
        // Same interface layout as extensions-lib (default methods + DefaultImpls), so extensions link against us.
        jvmDefault.set(JvmDefaultMode.ENABLE)
    }
}

tasks.withType<JavaCompile>().configureEach {
    options.release.set(17)
}

application {
    mainClass.set("yomi.host.MainKt")
    // About 100 MB with MangaDex loaded. The metaspace headroom is for many extensions at once.
    // Note: -XX:+UseCompactObjectHeaders (JEP 519), --enable-native-access=ALL-UNNAMED (JDK 22+), & AOT cache
    // (JEP 483/514/515) are gated on JVM 25+ in L3.1.1 so the dev/CI launcher stays runnable on JDK 17–24 too.
    applicationDefaultJvmArgs = listOf(
        // Bitmap and Canvas use AWT, which mustn't open a window or a Dock icon.
        "-Djava.awt.headless=true",
        "-Xms16m", "-Xmx96m", "-XX:+UseSerialGC",
        "-XX:MinHeapFreeRatio=15", "-XX:MaxHeapFreeRatio=35",
        "-XX:TieredStopAtLevel=1", "-Xss512k",
        "-XX:ReservedCodeCacheSize=24m", "-XX:MaxMetaspaceSize=96m",
    )
}

dependencyLocking {
    lockAllConfigurations()
}

tasks.test {
    useJUnitPlatform()
    jvmArgs("-Djava.awt.headless=true")
    if (JavaVersion.current() >= JavaVersion.VERSION_22) {
        jvmArgs("--enable-native-access=ALL-UNNAMED")
    }
}
