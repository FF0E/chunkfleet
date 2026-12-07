dependencyResolutionManagement {
    repositories {
        mavenCentral()
        maven("https://repo.papermc.io/repository/maven-public/")
    }
}
rootProject.name = "chunkfleet-base"
include("core", "paper", "velocity")
