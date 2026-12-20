# The Rust library calls into these classes over JNI by name.
-keep class com.rushrome.browser.** { *; }
-include src/main/kotlin/com/rushrome/browser/generated/proguard-wry.pro
