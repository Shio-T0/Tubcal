# Rooms are found by name (Modules.kt), and Rust calls back by name (Rust.kt).
-keep class * implements tubcal.core.Module { *; }
-keepclasseswithmembers class * { native <methods>; }
-keep class * extends tubcal.core.Rust { *; }
-keep class tubcal.core.Rust { *; }
-dontobfuscate
