plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "io.github.hellcatxyz.openlink"
    compileSdk = 37

    defaultConfig {
        applicationId = "io.github.hellcatxyz.openlink"
        // TLS 1.3 is available on every device from API 29 (Android 10).
        minSdk = 29
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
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

    androidTestImplementation(testFixtures(project(":core")))
    androidTestImplementation(libs.kotlinx.serialization.json)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.ext.junit)
}
