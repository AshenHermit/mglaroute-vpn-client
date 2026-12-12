package com.mglaroute.client

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.net.VpnService
import android.os.Binder
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat

/**
 * Owns the Android VPN interface for one session. The TUN descriptor is
 * detached and handed to the xray core by the Rust side; no subscription URL,
 * credential or raw config is ever placed in a log or an intent extra.
 */
class MglarouteVpnService : VpnService() {
    inner class LocalBinder : Binder() {
        fun service(): MglarouteVpnService = this@MglarouteVpnService
    }

    private val binder = LocalBinder()
    private var hasSession = false

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
        startForeground(NOTIFICATION_ID, notification())
        active = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Shade actions land here. They only record the request; the Rust
        // action loop polls takePendingAction() and runs the real
        // connect/disconnect/exit paths, because the TUN fd is handed to
        // xray by Rust and a Kotlin-only stop would orphan the core.
        when (intent?.action) {
            ACTION_TOGGLE_VPN -> pendingAction = ACTION_TOGGLE_VPN
            ACTION_STOP_PROCESS -> pendingAction = ACTION_STOP_PROCESS
        }
        // The interface is created by startSession() once the plugin binds.
        // No restart after process death: a restarted service would show a
        // foreground notification with no TUN fd behind it.
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? =
        // The system binds with the VPN service action; keep the platform
        // binder for that path and expose the local binder only to our plugin.
        if (intent?.action == "android.net.VpnService") super.onBind(intent) else binder

    override fun onDestroy() {
        // Drop plugin-visible session state; the fd is owned by the core after
        // handoff and is deliberately not closed here.
        hasSession = false
        active = null
        pendingAction = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    /** Returns the detached TUN fd, or null when the interface could not be created. */
    fun startSession(args: VpnStartArgs): Int? {
        // Foreground service must be live before a blocking VpnService is built.
        startForeground(NOTIFICATION_ID, notification())

        val builder = Builder()
            .setSession(SESSION_NAME)
            .setBlocking(true)
        val (addressHost, addressPrefix) = splitCidr(
            if (args.address.isBlank()) "10.10.0.1/30" else args.address,
        )
        builder.addAddress(addressHost, addressPrefix)
        builder.addDnsServer(if (args.dns.isBlank()) "10.10.0.2" else args.dns)
        val routes = if (args.routes.isEmpty()) listOf("0.0.0.0/0") else args.routes
        for (route in routes) {
            val (routeHost, routePrefix) = splitCidr(route.removePrefix("ip:"))
            builder.addRoute(routeHost, routePrefix)
        }
        // Exclude the app itself so VPN traffic cannot loop back into the core.
        builder.addDisallowedApplication(packageName)
        for (pkg in args.disallowedPackages) {
            if (pkg != packageName) builder.addDisallowedApplication(pkg)
        }

        val parcelFd = try {
            builder.establish()
        } catch (_: SecurityException) {
            null
        } ?: return null
        hasSession = true
        return parcelFd.detachFd()
    }

    fun stopSession() {
        hasSession = false
        stopSelf()
    }

    fun isEstablished(): Boolean = hasSession

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "VPN connection",
            NotificationManager.IMPORTANCE_LOW,
        )
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    private fun splitCidr(value: String): Pair<String, Int> {
        val host = value.substringBefore('/')
        val prefix = value.substringAfter('/').toIntOrNull()
            ?: if (host.contains(':')) 128 else 32
        return host to prefix
    }

    private fun notification(): Notification {
        val intent = Intent(this, MainActivity::class.java)
        val pendingIntent = PendingIntent.getActivity(
            this,
            0,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val toggleIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, MglarouteVpnService::class.java).setAction(ACTION_TOGGLE_VPN),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stopIntent = PendingIntent.getService(
            this,
            2,
            Intent(this, MglarouteVpnService::class.java).setAction(ACTION_STOP_PROCESS),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_vpn)
            .setContentTitle("mglaroute VPN")
            .setOngoing(true)
            .setContentIntent(pendingIntent)
            .addAction(
                android.R.drawable.ic_menu_compass,
                "Open app",
                pendingIntent,
            )
            .addAction(
                android.R.drawable.ic_lock_power_off,
                "Toggle VPN",
                toggleIntent,
            )
            .addAction(
                android.R.drawable.ic_menu_close_clear_cancel,
                "Stop",
                stopIntent,
            )
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "mglaroute-vpn"
        private const val NOTIFICATION_ID = 4101
        private const val SESSION_NAME = "mglaroute"

        const val ACTION_TOGGLE_VPN = "com.mglaroute.client.action.TOGGLE_VPN"
        const val ACTION_STOP_PROCESS = "com.mglaroute.client.action.STOP_PROCESS"

        /**
         * One pending shade request. Written by onStartCommand on the main
         * thread, taken (read + clear) by the plugin command the Rust action
         * loop polls. A second tap overwrites the first: latest intent wins,
         * which is what a toggle/stop button should mean.
         */
        @Volatile
        var pendingAction: String? = null

        @Volatile
        var active: MglarouteVpnService? = null
            private set

        /** Atomically take the pending shade action, or null when none. */
        fun takePendingAction(): String? {
            val action = pendingAction
            pendingAction = null
            return action
        }

        /** Record a shade action without a live service instance. */
        fun enqueueAction(action: String) {
            pendingAction = action
        }
    }
}
