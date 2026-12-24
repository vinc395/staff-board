buildscript {
    dependencies {
        // (Android's plugin wants one, although the app has no Kotlin: a version for both.)
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.0")
    }
}

plugins {
    id("com.android.application") version "9.1.1" apply false
}
