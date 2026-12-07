plugins { `java-library` }
version = "0.1.2"

dependencies {
    compileOnly(libs.paper.api)
    implementation(project(":core"))
}

tasks.withType<JavaCompile>().configureEach { options.release = 25 }

tasks.processResources {
    val version = project.version.toString()
    inputs.property("version", version)
    filesMatching("plugin.yml") { filter { it.replace("@version@", version) } }
}

// Base.jar carries the core's classes, since Paper gives a plugin no class path of its own.
tasks.jar {
    archiveFileName = "Base.jar"
    dependsOn(configurations.runtimeClasspath)
    from({ configurations.runtimeClasspath.get().map { zipTree(it) } }) { exclude("META-INF/MANIFEST.MF") }
}
