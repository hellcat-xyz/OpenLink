# OpenLink release keep rules. Most rules come from the libraries' consumer rules.

# Serializable protocol and settings classes: keep generated serializers and companions so
# kotlinx-serialization finds them (covered by the library rules; repeated here for the
# project's own packages to keep the wire format independent of R8 versions).
-keepclassmembers class io.github.hellcatxyz.openlink.** {
    *** Companion;
}
-keepclasseswithmembers class io.github.hellcatxyz.openlink.** {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep,includedescriptorclasses class io.github.hellcatxyz.openlink.**$$serializer { *; }

# Readable stack traces in local logs without shipping names of private code paths.
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile
