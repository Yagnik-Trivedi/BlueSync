# JSch finds its parts by name, so the shrinker cannot see which are used.
-keep class com.jcraft.jsch.** { *; }
# Its optional parts, which need other libraries and are not used here.
-dontwarn com.jcraft.jsch.**
-dontwarn com.sun.jna.**
-dontwarn org.apache.logging.log4j.**
-dontwarn org.bouncycastle.**
-dontwarn org.ietf.jgss.**
-dontwarn org.newsclub.net.unix.**
-dontwarn org.slf4j.**
