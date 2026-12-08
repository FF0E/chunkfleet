plugins { `java-library` }
version = "0.2.0"

// A module's own plugin compiles the base in and carries it in its jar with the core, since Paper gives a plugin no
// class path of its own.
dependencies {
    compileOnly(libs.paper.api)
    api(project(":core"))
}

tasks.withType<JavaCompile>().configureEach { options.release = 25 }
