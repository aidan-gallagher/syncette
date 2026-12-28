# Rust finds these by their names.
-keep class app.syncette.Native { *; }
-keep class app.syncette.Listener { *; }
-keepclassmembers class * implements app.syncette.Listener { void onReport(java.lang.String, java.lang.String); }
-keep class org.rustls.platformverifier.** { *; }
