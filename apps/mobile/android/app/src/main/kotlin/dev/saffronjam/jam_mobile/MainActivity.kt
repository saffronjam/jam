package dev.saffronjam.jam_mobile

import android.app.UiModeManager
import android.os.Build
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    // At the root Flutter would finish this activity and destroy the engine that owns SSH.
    override fun popSystemNavigator(): Boolean = isTaskRoot && moveTaskToBack(false)

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "dev.saffronjam.jam_mobile/appearance")
            .setMethodCallHandler { call, result ->
                if (call.method != "setColorMode") {
                    result.notImplemented()
                    return@setMethodCallHandler
                }
                val mode = when (call.arguments) {
                    "dark" -> UiModeManager.MODE_NIGHT_YES
                    "light" -> UiModeManager.MODE_NIGHT_NO
                    "system" -> UiModeManager.MODE_NIGHT_AUTO
                    else -> {
                        result.error("invalid_mode", "Unknown color mode", null)
                        return@setMethodCallHandler
                    }
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    getSystemService(UiModeManager::class.java).setApplicationNightMode(mode)
                }
                result.success(null)
            }
    }
}
