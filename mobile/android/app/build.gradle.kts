import java.util.Properties

plugins {
    id("com.android.application")
}

// The key the app is signed with. An update must be signed with the same one, or phones refuse it:
// keep the folder "signing" safe. (tools/build-android.js makes it the first time.)
val signingFolder = System.getenv("STAFF_BOARD_SIGNING")?.let { File(it) } ?: rootProject.file("signing")
val signing = Properties().apply {
    val file = signingFolder.resolve("signing.properties")
    if (file.isFile) file.inputStream().use { load(it) }
}

android {
    namespace = "app.staffboard.mobile"
    compileSdk = 37
    defaultConfig {
        applicationId = "app.staffboard.mobile"
        // Android 8 and later: phones, tablets and Chromebooks since 2017.
        minSdk = 26
        targetSdk = 36
        versionCode = 200
        versionName = "0.2.0"
    }
    signingConfigs {
        if (signing.containsKey("password")) create("own") {
            storeFile = signingFolder.resolve("staff-board.jks")
            storePassword = signing.getProperty("password")
            keyAlias = "staff-board"
            keyPassword = signing.getProperty("password")
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("own")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        abortOnError = true
        checkReleaseBuilds = false
    }
}
