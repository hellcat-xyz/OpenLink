import java.io.File
import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

// Release signing (docs/RELEASING.md). Nothing secret is in the repository: the keystore and a
// properties file naming it live outside it (OPENLINK_SIGNING_PROPERTIES), and the password comes
// from OPENLINK_KEYSTORE_PASSWORD for one build. Without them the release APK stays unsigned.
val releaseSigning: Properties? = providers.environmentVariable("OPENLINK_SIGNING_PROPERTIES").orNull
    ?.let { File(it) }
    ?.also { require(it.isFile) { "OPENLINK_SIGNING_PROPERTIES does not point to a file" } }
    ?.let { f -> Properties().apply { f.inputStream().use { load(it) } } }

android {
    namespace = "io.github.hellcatxyz.openlink"
    compileSdk = 37

    signingConfigs {
        if (releaseSigning != null) {
            create("release") {
                val password = providers.environmentVariable("OPENLINK_KEYSTORE_PASSWORD").orNull
                    ?: error("OPENLINK_KEYSTORE_PASSWORD is not set")
                storeFile = File(requireNotNull(releaseSigning.getProperty("storeFile")) { "storeFile missing" })
                keyAlias = requireNotNull(releaseSigning.getProperty("keyAlias")) { "keyAlias missing" }
                // PKCS12 keystores use one password for the store and the key.
                storePassword = password
                keyPassword = password
                storeType = "PKCS12"
                // minSdk 29: APK Signature Scheme v2 and v3 cover every supported device.
                enableV1Signing = false
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    defaultConfig {
        applicationId = "io.github.hellcatxyz.openlink"
        manifestPlaceholders["openlinkAppLabel"] = "OpenLink"
        // TLS 1.3 is available on every device from API 29 (Android 10).
        minSdk = 29
        targetSdk = 37
        versionCode = 4
        versionName = "0.4.0-alpha.1"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildFeatures {
        compose = true
    }

    buildTypes {
        debug {
            // Opt-in physical-device build; never replaces the owner-signed app.
            if (providers.gradleProperty("openlinkSideBySide").orNull == "true") {
                applicationIdSuffix = ".webcamtest"
                versionNameSuffix = "-webcamtest"
                manifestPlaceholders["openlinkAppLabel"] = "OpenLink Camera Test"
            }
        }
        release {
            signingConfig = signingConfigs.findByName("release")
            // R8 code and resource shrinking (D-28). Libraries ship their own keep rules
            // (kotlinx-serialization, CameraX, Compose); manifest components are kept by AAPT.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets {
        // The shared conformance fixtures are packaged with the instrumented tests so the same
        // vectors run on the Android runtime.
        getByName("androidTest").assets.directories.add(
            rootDir.resolve("../../protocol/fixtures/v1").canonicalPath,
        )
    }
}

dependencies {
    implementation(project(":core"))

    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.service)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    debugImplementation(libs.compose.ui.tooling)
    implementation(libs.camerax.camera2)
    implementation(libs.camerax.lifecycle)
    implementation(libs.camerax.view)
    implementation(libs.zxing.core)

    androidTestImplementation(testFixtures(project(":core")))
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.ext.junit)
}
