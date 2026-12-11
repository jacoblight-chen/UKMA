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
    // `20240302` is 404 on Maven Central (never published / retracted);
    // pin to the latest resolvable release (per the central metadata).
    implementation("org.json:json:20260814")
}

intellij {
    version.set("2024.1")
    type.set("IC") // IntelliJ Community
    plugins.set(listOf())
}

kotlin {
    jvmToolchain(17)
}

// `buildPlugin` produces build/distributions/ukma-jetbrains-<version>.zip
// (the version comes from `gradle.properties` and matches
// `plugin.xml`'s <version>). No extra task wiring is needed: the
// org.jetbrains.intellij 1.17.4 plugin registers its own packaging
// tasks (there is no `copyResources` task in this plugin version).