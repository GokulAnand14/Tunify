# Keep JNI bridge classes, callbacks, and native methods intact under R8/ProGuard.
-keep class dev.tunify.app.TunifyNative { *; }
-keep class dev.tunify.app.TunifyNative$* { *; }
-keep interface dev.tunify.app.TunifyNativeCallback { *; }
-keep class * implements dev.tunify.app.TunifyNativeCallback { *; }

# Keep WebView @JavascriptInterface bridges for BotGuard and SABR extraction.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod,SourceFile,LineNumberTable
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
-keep class dev.tunify.app.BotGuardWorker$JsBridge { *; }

# Keep Capacitor plugin methods and Media3 service / ContentProvider entrypoints.
-keep @com.getcapacitor.annotation.CapacitorPlugin class * { *; }
-keepclassmembers class * extends com.getcapacitor.Plugin {
    @com.getcapacitor.PluginMethod <methods>;
}
-keep class dev.tunify.app.TunifyEnginePlugin { *; }
-keep class dev.tunify.app.TunifyMediaService { *; }
-keep class dev.tunify.app.TunifyArtworkProvider { *; }
