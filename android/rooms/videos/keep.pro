# What the shrinker (R8) leaves alone. NewPipeExtractor carries a JavaScript engine, Rhino,
# that looks its own classes up by name, and finds its words for "3 days ago" the same way.
# Release builds are shrunk only while this file is here (app/build.gradle.kts).
-keep class org.mozilla.javascript.** { *; }
-keep class org.mozilla.classfile.ClassFileWriter { *; }
-keep class org.schabi.newpipe.extractor.timeago.patterns.** { *; }

# Parts of Rhino for desktop Java, never reached on a phone.
-dontwarn org.mozilla.javascript.tools.**
-dontwarn java.beans.**
-dontwarn jdk.dynalink.**
-dontwarn javax.script.**
