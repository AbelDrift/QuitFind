package de.nulide.findmydevice.quitfind

import android.content.Context
import com.google.gson.JsonParser
import de.nulide.findmydevice.data.EncryptedSettingsRepository
import de.nulide.findmydevice.data.Settings
import de.nulide.findmydevice.data.SettingsRepository
import de.nulide.findmydevice.net.FMD_SERVER_PROTO_V2
import de.nulide.findmydevice.net.FmdServerApiV2RepoSpec
import de.nulide.findmydevice.net.FmdServerApiV2Repository
import de.nulide.findmydevice.services.ServerConnectivityCheckService
import de.nulide.findmydevice.services.ServerLocationUploadService
import de.nulide.findmydevice.services.isRegisteredWithUnifiedPush
import de.nulide.findmydevice.utils.encodeBase64
import java.security.SecureRandom
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush

/**
 * QuitFind: let the FMD part of this app use a device account from the owner's register, without
 * its password. The register keeps K_pwk, and after a login FMD v2 stores exactly that (plus the
 * master key, an access token and the ID), so we store the same and skip the password login.
 */
object QfThisPhone {
    /** The account the FMD part of this app uses now, or null. */
    fun current(context: Context): String? {
        val s = SettingsRepository.getInstance(context)
        return (s.get(Settings.SET_FMDSERVER_ID) as String).takeIf { it.isNotBlank() && s.serverAccountExists() }
    }

    /** Log the FMD part in as [username]. Blocking (network): call it off the main thread. */
    fun takeOver(context: Context, server: String, username: String, pwk: ByteArray) {
        val session = QfAuth.loginWithPwk(QfApi(server), username, pwk) // also proves the key is right
        val settings = SettingsRepository.getInstance(context)
        val enc = EncryptedSettingsRepository.getInstance(context)
        settings.set(Settings.SET_FMDSERVER_URL, server.trim().trimEnd('/'))
        settings.set(Settings.SET_FMDSERVER_ID, username)
        enc.putString(EncryptedSettingsRepository.KEY_FMDSERVER_V2_MASTER_KEY, session.keys.masterKey.encodeBase64())
        enc.putString(EncryptedSettingsRepository.KEY_FMDSERVER_V2_PASSWORD_KEY, pwk.encodeBase64())
        enc.setCachedAccessToken(session.token)
        settings.set(Settings.SET_FMD_CRYPT_PROTO, FMD_SERVER_PROTO_V2)
        settings.set(Settings.SET_FMD_SERVER_LAST_CONNECTIVITY_UNIX_TIME, System.currentTimeMillis())
        FmdServerApiV2Repository.getInstance(FmdServerApiV2RepoSpec(context)).initServicePub()
        // the same as FMD's own add-account screen after a successful login
        ServerLocationUploadService.scheduleRecurring(context)
        ServerConnectivityCheckService.scheduleJob(context)
        // the new account needs this phone's push address: renewing makes the distributor send it again and
        // onNewEndpoint posts it for the account set above (FMD itself renews only on app start)
        if (isRegisteredWithUnifiedPush(context)) UnifiedPush.register(context, INSTANCE_DEFAULT, null, null)
    }

    /**
     * A phone that is not in the register yet: a new machine account (random name and password that
     * nobody needs) plus its register entry, using the registration token from the register settings.
     */
    fun addNew(owner: QfSession, name: String): QfDevice {
        val kek = QfCrypto.deviceKek(owner.username, owner.keys.masterKey)
        val token = owner.api.getData(owner.token, "device").firstNotNullOfOrNull { item ->
            val json = QfCrypto.decrypt(kek, "device", owner.username, item)?.decodeToString() ?: return@firstNotNullOfOrNull null
            runCatching { JsonParser.parseString(json).asJsonObject }.getOrNull()
                ?.takeIf { it["kind"]?.asString == "settings" }?.get("registrationToken")?.asString
        } ?: ""
        val rnd = SecureRandom()
        val username = "ph-" + ByteArray(8).also(rnd::nextBytes).toHexString()
        val (session, pwk) = owner.api.register(username, QfApi.b64(ByteArray(24).also(rnd::nextBytes)), token)
        val now = System.currentTimeMillis()
        val entry = mapOf(
            "v" to 1, "kind" to "device", "username" to username, "server" to "", "pwk64" to QfApi.b64(pwk),
            "name" to name, "type" to "phone", "addedAt" to now,
        )
        try {
            owner.api.postData(owner.token, "device", listOf(QfCrypto.encrypt(kek, "device", owner.username, QfApi.gson.toJson(entry).toByteArray(), unixMillis = now)))
        } catch (e: Exception) {
            runCatching { owner.api.deleteAccount(session.token) } // no orphan account without a register entry
            throw e
        }
        return QfDevice("", username, QfApi.b64(pwk), name, "phone", null, null, now)
    }
}
