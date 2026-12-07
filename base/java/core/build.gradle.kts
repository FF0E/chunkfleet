plugins { `java-library` }

// Paper and Velocity both bring Gson, so the core compiles against it and uses theirs.
dependencies {
    compileOnly(libs.gson)
    testImplementation(libs.gson)
    testImplementation(libs.junit.jupiter)
    testRuntimeOnly(libs.junit.platform.launcher)
}

tasks.withType<JavaCompile>().configureEach { options.release = 25 }
tasks.test { useJUnitPlatform() }
