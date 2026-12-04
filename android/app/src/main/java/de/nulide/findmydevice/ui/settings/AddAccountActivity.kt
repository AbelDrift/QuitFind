package de.nulide.findmydevice.ui.settings

import android.annotation.SuppressLint
import android.content.Context
import android.content.DialogInterface
import android.content.Intent
import android.os.Bundle
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.webkit.URLUtil
import android.webkit.WebView
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AlertDialog
import androidx.lifecycle.lifecycleScope
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import de.nulide.findmydevice.BuildConfig
import de.nulide.findmydevice.R
import de.nulide.findmydevice.quitfind.QfOwnerStore
import de.nulide.findmydevice.data.RegistrationTokenRepository
import de.nulide.findmydevice.data.Settings
import de.nulide.findmydevice.data.SettingsRepository
import de.nulide.findmydevice.net.FmdServerApiService
import de.nulide.findmydevice.net.FmdServerApiV1RepoSpec
import de.nulide.findmydevice.net.FmdServerApiV1Repository
import de.nulide.findmydevice.net.FmdServerApiV2RepoSpec
import de.nulide.findmydevice.net.FmdServerApiV2Repository
import de.nulide.findmydevice.net.FmdServerRepository
import de.nulide.findmydevice.net.MinRequiredVersionResult
import de.nulide.findmydevice.net.ProtoVersion
import de.nulide.findmydevice.net.ServerError
import de.nulide.findmydevice.net.isMinRequiredVersion
import de.nulide.findmydevice.services.ServerConnectivityCheckService
import de.nulide.findmydevice.services.ServerLocationUploadService
import de.nulide.findmydevice.ui.FmdActivity
import de.nulide.findmydevice.ui.UiUtil.Companion.setupEdgeToEdgeAppBar
import de.nulide.findmydevice.ui.UiUtil.Companion.setupEdgeToEdgeScrollView
import de.nulide.findmydevice.utils.CypherUtils.MIN_PASSWORD_LENGTH
import de.nulide.findmydevice.utils.Utils.Companion.copyToClipboard
import de.nulide.findmydevice.utils.Utils.Companion.openUrl
import de.nulide.findmydevice.utils.log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.apache.maven.artifact.versioning.ComparableVersion
import java.util.Calendar
import java.util.TimeZone

class AddAccountActivity : FmdActivity(), TextWatcher {

    private val TAG = AddAccountActivity::class.simpleName

    private lateinit var editTextServerUrl: EditText
    private lateinit var textViewServerVersion: TextView
    private lateinit var btnLogin: Button
    private lateinit var btnRegister: Button

    private lateinit var settingsRepo: SettingsRepository
    private lateinit var fmdServerRepo: FmdServerApiService
    private lateinit var registrationTokensRepo: RegistrationTokenRepository

    private var loadingDialog: AlertDialog? = null

    private var lastTextChangedMillis: Long = 0

    private var serverVersion = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_add_account)

        setupEdgeToEdgeAppBar(findViewById(R.id.appBar))
        setupEdgeToEdgeScrollView(findViewById(R.id.scrollView))

        settingsRepo = SettingsRepository.getInstance(this)
        fmdServerRepo = FmdServerRepository(this).getApiService()
        registrationTokensRepo = RegistrationTokenRepository.getInstance(this)

        if (settingsRepo.serverAccountExists()) {
            val fmdServerIntent = Intent(this, FMDServerActivity::class.java)
            finish()
            startActivity(fmdServerIntent)
        }

        val btnOpenWebsite = findViewById<Button>(R.id.buttonOpenFmdServerWebsite)
        btnOpenWebsite.setOnClickListener { _ ->
            openUrl(this, "https://fmd-foss.org/docs/fmd-server/overview")
        }

        // Actively opt-in to using the "official" server
        val btnUseDefaultServer = findViewById<Button>(R.id.buttonUseDefaultServer)
        btnUseDefaultServer.setOnClickListener { _ -> editTextServerUrl.setText(BuildConfig.DEFAULT_FMD_SERVER_URL) }

        editTextServerUrl = findViewById(R.id.editTextServerUrl)
        editTextServerUrl.addTextChangedListener(this)

        textViewServerVersion = findViewById(R.id.textViewServerVersion)

        btnLogin = findViewById(R.id.buttonLogin)
        btnLogin.setOnClickListener { view: View -> this.onLoginClicked(view) }

        btnRegister = findViewById(R.id.buttonRegister)
        btnRegister.setOnClickListener { view: View -> this.onRegisterClicked(view) }

        var lastKnownServerUrl = settingsRepo.get(Settings.SET_FMDSERVER_URL) as String

        // TODO Remove at some point
        // Currently needed for devices that have saved an invalid url in 0.15.0
        // and can't open AddAccount Activity
        if (!URLUtil.isValidUrl(lastKnownServerUrl)) {
            settingsRepo.remove(Settings.SET_FMDSERVER_URL)
            lastKnownServerUrl = ""
        }

        // This must be after btnRegister and btnLogin are assigned,
        // because it causes a call to afterTextChanged, which then accesses btnRegister.
        editTextServerUrl.setText(lastKnownServerUrl)

        getAndShowServerVersion(this, lastKnownServerUrl)
    }

    private fun prefillRegistrationToken(editText: EditText) {
        val serverUrl = settingsRepo.get(Settings.SET_FMDSERVER_URL) as String
        val cachedToken = registrationTokensRepo.get(serverUrl)
        editText.setText(cachedToken)
    }

    private fun cacheRegistrationToken(token: String) {
        val serverUrl = settingsRepo.get(Settings.SET_FMDSERVER_URL) as String
        registrationTokensRepo.set(serverUrl, token)
    }

    private fun onRegisterClicked(view: View) {
        val context = view.context
        val registerLayout = layoutInflater.inflate(R.layout.dialog_register, null)

        val usernameInput = registerLayout.findViewById<EditText>(R.id.editTextUsername)
        val passwordInput = registerLayout.findViewById<EditText>(R.id.editTextPassword)
        val registrationTokenInput =
            registerLayout.findViewById<EditText>(R.id.editTextRegistrationToken)

        prefillRegistrationToken(registrationTokenInput)

        val registerDialog = MaterialAlertDialogBuilder(context)
            .setTitle(context.getString(R.string.Settings_FMDServer_Register))
            .setView(registerLayout)
            .setCancelable(false)
            .setNegativeButton(getString(R.string.cancel), null)
            .setPositiveButton(getString(R.string.Ok)) { _, _ ->
                showLoadingIndicator(context)

                val username = usernameInput.text.toString()
                val password = passwordInput.text.toString() // geheimen-check: ok (invoerveld)
                val registrationToken = registrationTokenInput.text.toString()

                cacheRegistrationToken(registrationToken)

                if (username.isEmpty() || password.isEmpty()) {
                    Toast.makeText(
                        context, R.string.Settings_FMDServer_Error_id_or_pw_empty, Toast.LENGTH_LONG
                    ).show()
                    loadingDialog?.cancel()
                } else if (password.length < MIN_PASSWORD_LENGTH) {
                    Toast.makeText(context, R.string.password_min_length, Toast.LENGTH_LONG).show()
                    loadingDialog?.cancel()
                } else {
                    // Key generation and password hashing is expensive-ish, so we don't want
                    // to do it on the UI thread (e.g., it would block the loading indicator).
                    lifecycleScope.launch(Dispatchers.IO) {
                        val fmdServerRepo = getTemporaryApiService()
                        fmdServerRepo.register(
                            username,
                            password,
                            registrationToken,
                            this@AddAccountActivity::onRegisterOrLoginSuccess,
                            this@AddAccountActivity::onRegisterOrLoginError,
                        )
                    }
                }
            }
        showPrivacyPolicyThenDialog(context, registerDialog)
    }

    private fun onLoginClicked(view: View) {
        val context = view.context
        val loginLayout = layoutInflater.inflate(R.layout.dialog_login, null)

        val idInput = loginLayout.findViewById<EditText>(R.id.editTextFMDID)
        idInput.setText(settingsRepo.get(Settings.SET_FMDSERVER_ID) as String) // cached for convenience

        val passwordInput = loginLayout.findViewById<EditText>(R.id.editTextPassword)

        val loginDialog = MaterialAlertDialogBuilder(context)
            .setTitle(context.getString(R.string.Settings_FMDServer_Login))
            .setView(loginLayout)
            .setCancelable(false)
            .setNegativeButton(getString(R.string.cancel), null)
            .setPositiveButton(getString(R.string.Ok)) { _, _ ->
                showLoadingIndicator(context)

                val id = idInput.text.toString()
                val password = passwordInput.text.toString() // geheimen-check: ok (invoerveld)

                // QuitFind: the owner account is never a device; the map tab's "This is …" takes over the phone's own account
                val owner = QfOwnerStore(context).get()?.username
                if (owner != null && id.trim().equals(owner, ignoreCase = true)) {
                    Toast.makeText(context, R.string.qf_owner_not_device, Toast.LENGTH_LONG).show()
                    loadingDialog?.cancel()
                    return@setPositiveButton
                }

                if (id.isNotEmpty() && password.isNotEmpty()) {
                    lifecycleScope.launch(Dispatchers.IO) {
                        val fmdServerRepo = getTemporaryApiService()
                        fmdServerRepo.login(
                            id,
                            password,
                            this@AddAccountActivity::onRegisterOrLoginSuccess,
                            this@AddAccountActivity::onRegisterOrLoginError,
                        )
                    }
                } else {
                    Toast.makeText(
                        context, R.string.Settings_FMDServer_Error_id_or_pw_empty, Toast.LENGTH_LONG
                    ).show()
                    loadingDialog?.cancel()
                }
            }
        showPrivacyPolicyThenDialog(context, loginDialog)
    }

    private fun showPrivacyPolicyThenDialog(
        context: Context,
        dialogToShowAfterAccepting: AlertDialog.Builder
    ) {
        val webView = WebView(context)
        webView.clearCache(true) // make sure to load the latest policy

        @SuppressLint("SetJavaScriptEnabled")
        webView.settings.apply {
            // JS is needed because the website is a React app
            javaScriptEnabled = true
            // DOM Storage is needed for the "follow system theme" of the React app to work
            domStorageEnabled = true
        }

        val url = editTextServerUrl.text.toString().removeSuffix("/") + "/privacy?embedded=true"
        webView.loadUrl(url)

        MaterialAlertDialogBuilder(context)
            .setTitle(getString(R.string.Settings_FMDServer_Alert_PrivacyPolicy_Title))
            .setView(webView)
            .setPositiveButton(getString(R.string.accept)) { _, _ -> dialogToShowAfterAccepting.show() }
            .setNegativeButton(getString(R.string.cancel), null)
            .setCancelable(false)
            .show()
    }

    private fun showLoadingIndicator(context: Context) {
        val loadingLayout = layoutInflater.inflate(R.layout.dialog_loading, null)
        loadingDialog =
            MaterialAlertDialogBuilder(context).setView(loadingLayout).setCancelable(false).create()
        loadingDialog?.show()
    }

    override fun beforeTextChanged(charSequence: CharSequence, i: Int, i1: Int, i2: Int) {
        // unused
    }

    override fun onTextChanged(charSequence: CharSequence, i: Int, i1: Int, i2: Int) {
        // unused
    }

    override fun afterTextChanged(editable: Editable) {
        if (editable === editTextServerUrl.text) {
            onNewUrlEntered(editTextServerUrl.text.toString().removeSuffix("/"))
        }
    }

    private fun onNewUrlEntered(url: String) {
        if (!URLUtil.isValidUrl(url)) {
            textViewServerVersion.text = getString(R.string.invalid_url)
            btnRegister.isEnabled = false
            btnLogin.isEnabled = false
            return
        }

        settingsRepo.set(Settings.SET_FMDSERVER_URL, url)
        if (url.isEmpty()) {
            btnRegister.isEnabled = false
            btnLogin.isEnabled = false
        } else {
            btnRegister.isEnabled = true
            btnLogin.isEnabled = true
        }
        getAndShowServerVersionWithDelay(this, url)
    }

    private fun onRegisterOrLoginSuccess(protoVersion: ProtoVersion) {
        runOnUiThread {
            val context = applicationContext
            loadingDialog?.cancel()

            if (!settingsRepo.serverAccountExists()) {
                Toast.makeText(
                    context,
                    "Failed: network success but account not saved in settings",
                    Toast.LENGTH_LONG
                ).show()
                return@runOnUiThread
            }

            settingsRepo.set(Settings.SET_FMD_CRYPT_PROTO, protoVersion)

            settingsRepo.set(
                Settings.SET_FMD_SERVER_LAST_CONNECTIVITY_UNIX_TIME,
                System.currentTimeMillis()
            )

            ServerLocationUploadService.scheduleRecurring(context)
            ServerConnectivityCheckService.scheduleJob(context)
            ServerConnectivityCheckService.notifyAboutConnectivityCheck(context)

            val fmdServerActivityIntent = Intent(context, FMDServerActivity::class.java)
            fmdServerActivityIntent.putExtra(FMDServerActivity.EXTRA_NEW_ACCOUNT, true)
            startActivity(fmdServerActivityIntent)
            finish()
        }
    }

    private fun onRegisterOrLoginError(error: ServerError) {
        runOnUiThread {
            loadingDialog?.cancel()

            var message = """
                ${getString(R.string.request_failed_status_code)}: ${error.statusCode}
                ${getString(R.string.request_failed_response_body)}: ${error.body}
                ${getString(R.string.request_failed_exception)}: ${error.message}
                """.trimIndent()

            if (error.statusCode == 401) {
                message = getString(R.string.server_registration_token_error)
            }

            val builder: AlertDialog.Builder = MaterialAlertDialogBuilder(this)
            builder.setTitle(R.string.request_failed_title)
            builder.setMessage(message)
            builder.setNeutralButton(R.string.copy) { _, _ ->
                copyToClipboard(this, getString(R.string.request_failed_title), message)
            }
            builder.setPositiveButton(R.string.Ok) { dialog: DialogInterface, _ -> dialog.dismiss() }
            builder.show()
        }
    }

    private fun getAndShowServerVersionWithDelay(context: Context, serverBaseUrl: String) {
        val DELAY_MILLIS: Long = 1500
        this.lastTextChangedMillis = Calendar.getInstance(TimeZone.getTimeZone("UTC")).timeInMillis

        // Only send the request to the URL if there has been no change within the last DELAY ms.
        // This prevents spamming the server with every keystroke.
        lifecycleScope.launch {
            delay(DELAY_MILLIS)
            val now = Calendar.getInstance(TimeZone.getTimeZone("UTC")).timeInMillis
            if (now - lastTextChangedMillis > DELAY_MILLIS) {
                getAndShowServerVersion(context, serverBaseUrl)
            }
        }
    }

    @SuppressLint("SetTextI18n")
    private fun getAndShowServerVersion(context: Context, serverBaseUrl: String) {
        if (serverBaseUrl.isEmpty()) {
            textViewServerVersion.text = ""
            return
        }

        lifecycleScope.launch(Dispatchers.IO) {
            isMinRequiredVersion(context, serverBaseUrl) { result ->
                runOnUiThread {
                    when (result) {
                        is MinRequiredVersionResult.Success -> {
                            serverVersion = result.actualVersion
                            textViewServerVersion.text =
                                "${context.getString(R.string.server_version)}: ${result.actualVersion}"
                        }

                        is MinRequiredVersionResult.ServerOutdated -> {
                            serverVersion = result.actualVersion

                            var warningText =
                                context.getString(R.string.server_version_error_low_version)
                            warningText = warningText.replace(
                                "{MIN}", result.minRequiredVersion
                            )
                            warningText = warningText.replace("{CURRENT}", result.actualVersion)
                            textViewServerVersion.text = warningText
                        }

                        is MinRequiredVersionResult.Error -> {
                            textViewServerVersion.text =
                                "${context.getString(R.string.server_version_error)}: ${result.message}"
                        }
                    }
                }
            }
        }
    }

    // During registration/login, use the highest possible API version, as indicated by the server version.
    private fun getTemporaryApiService(): FmdServerApiService {
        val minRequired = ComparableVersion("0.17.0")
        val currentVersion = ComparableVersion(serverVersion)

        if (currentVersion >= minRequired) {
            log().i(TAG, "Server version $currentVersion, using APIv2")
            val spec = FmdServerApiV2RepoSpec(this@AddAccountActivity)
            return FmdServerApiV2Repository.getInstance(spec)
        } else {
            log().i(TAG, "Server version $currentVersion, using APIv1")
            val spec = FmdServerApiV1RepoSpec(this@AddAccountActivity)
            return FmdServerApiV1Repository.getInstance(spec)
        }
    }
}
