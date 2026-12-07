plugins { `java-library` }

dependencies {
    compileOnly(libs.velocity.api)
    api(project(":core"))
}

tasks.withType<JavaCompile>().configureEach { options.release = 25 }
