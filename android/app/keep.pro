# Rust finds these by their names.
-keep class app.notetide.Native { *; }
-keep class app.notetide.Listener { *; }
-keepclassmembers class * implements app.notetide.Listener { void onReport(java.lang.String, java.lang.String); }
-keep class org.rustls.platformverifier.** { *; }
