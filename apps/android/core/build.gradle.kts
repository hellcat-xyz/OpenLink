import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlin.jvm)
    `java-test-fixtures`
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

tasks.withType<JavaCompile>().configureEach {
    options.release.set(17)
}

kotlin {
    explicitApi()
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        // Compile against the JDK 17 API surface, which Android API 29+ supports, not the build JDK's.
        freeCompilerArgs.add("-Xjdk-release=17")
    }
}

dependencies {
    // Coroutine types (Channel, Flow) appear in the public API.
    api(libs.kotlinx.coroutines.core)
    implementation(libs.kotlinx.serialization.json)

    testFixturesImplementation(libs.kotlinx.serialization.json)
}

val fixturesDir: File = rootDir.resolve("../../protocol/fixtures/v1").canonicalFile

testing {
    suites {
        named<JvmTestSuite>("test") {
            useJUnitJupiter(libs.versions.junit.jupiter)
            dependencies {
                implementation(testFixtures(project()))
                implementation(libs.kotlinx.serialization.json)
            }
            targets.all {
                testTask.configure {
                    systemProperty("openlink.fixtures", fixturesDir.path)
                    inputs.dir(fixturesDir).withPathSensitivity(PathSensitivity.RELATIVE)
                }
            }
        }

        // Live tests against `openlink-cli serve`; run through scripts/interop.ps1.
        register<JvmTestSuite>("interopTest") {
            useJUnitJupiter(libs.versions.junit.jupiter)
            dependencies {
                implementation(project())
                implementation(libs.kotlinx.coroutines.core)
                implementation(libs.kotlinx.serialization.json)
            }
            targets.all {
                testTask.configure {
                    val addr = providers.gradleProperty("openlink.interop.addr")
                    onlyIf("openlink.interop.addr is set") { addr.isPresent }
                    systemProperty("openlink.interop.addr", addr.getOrElse(""))
                    // The server is external state; never treat results as up to date.
                    outputs.upToDateWhen { false }
                }
            }
        }
    }
}
