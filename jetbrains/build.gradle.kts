// UKMA JetBrains plugin — Gradle build (scaffold).
//
// Honest boundary (ADR-099): this build runs in CI only when the IntelliJ
// Platform SDK is available on the runner (gated by `UKMA_JETBRAINS_SDK`).
// Without the SDK the CI job reports `sdk: skipped` and makes no parity
// claim; the distributable `.zip` claim holds only while a green runner
// exists. Run it on a machine with the SDK to produce the `.zip`.

plugins {
    kotlin("jvm") version "1.9.24"
    id("org.jetbrains.intellij") version "1.17.4"
}

repositories {
    mavenCentral()
}

// The plugin is a thin client: it talks to the UKMA server over REST and
// carries no analysis / indexing / model logic.
dependencies {
    implementation("org.jetbrains.kotlin:kotlin-stdlib:1.9.24")
    implementation("org.json:json:20240302")
}

intellij {
    version.set("2024.1")
    type.set("IC") // IntelliJ Community
    plugins listOf()
}

kotlin {
    jvmToolchain(17)
}

// Produce the plugin archive under build/distributions/ukma-jetbrains.zip.
tasks.buildPlugin {
    tasks.named<Copy>("copyResources") {
        duplicatesStrategy = DuplicatesStrategy.EXCLUDE
    }
}