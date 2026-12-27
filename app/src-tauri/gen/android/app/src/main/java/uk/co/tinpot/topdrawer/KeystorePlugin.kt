package uk.co.tinpot.topdrawer

import android.app.Activity
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class WrapArgs {
  lateinit var key: String
}

@InvokeArg
class UnwrapArgs {
  lateinit var wrapped: String
}

// Wraps the store key with a key that never leaves the Android Keystore and
// that works only once the person has shown a fingerprint, face or the
// screen lock. The wrapped bytes are kept by the Rust side; this class keeps
// nothing.
//
// Android 11 and later: the Keystore key is good for one use per
// authentication, and the prompt is tied to that use. Earlier versions
// cannot tie the screen lock to a single use, so there the key works for a
// few seconds after the prompt succeeds.
@TauriPlugin
class KeystorePlugin(private val activity: Activity) : Plugin(activity) {
  private val perUse = Build.VERSION.SDK_INT >= 30
  private val allowed =
    if (perUse) BIOMETRIC_STRONG or DEVICE_CREDENTIAL else BIOMETRIC_WEAK or DEVICE_CREDENTIAL

  @Command
  fun available(invoke: Invoke) {
    val out = JSObject()
    out.put(
      "available",
      BiometricManager.from(activity).canAuthenticate(allowed) == BiometricManager.BIOMETRIC_SUCCESS
    )
    invoke.resolve(out)
  }

  @Command
  fun wrap(invoke: Invoke) {
    val plain = Base64.decode(invoke.parseArgs(WrapArgs::class.java).key, B64)
    authenticate(
      invoke,
      "Set up Top Drawer",
      { cipher -> cipher.init(Cipher.ENCRYPT_MODE, newKey()) },
      { cipher ->
        val sealed = cipher.doFinal(plain)
        JSObject().apply { put("wrapped", Base64.encodeToString(cipher.iv + sealed, B64)) }
      }
    )
  }

  @Command
  fun unwrap(invoke: Invoke) {
    val wrapped = Base64.decode(invoke.parseArgs(UnwrapArgs::class.java).wrapped, B64)
    if (wrapped.size <= IV_BYTES) {
      invoke.reject("The stored key is damaged.")
      return
    }
    authenticate(
      invoke,
      "Unlock Top Drawer",
      { cipher ->
        val keys = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        val key = keys.getKey(ALIAS, null) as SecretKey? ?: throw IllegalStateException(GONE)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, wrapped, 0, IV_BYTES))
      },
      { cipher ->
        val plain = cipher.doFinal(wrapped, IV_BYTES, wrapped.size - IV_BYTES)
        JSObject().apply { put("key", Base64.encodeToString(plain, B64)) }
      }
    )
  }

  private fun newKey(): SecretKey {
    val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setUserAuthenticationRequired(true)
    if (Build.VERSION.SDK_INT >= 30) {
      spec.setUserAuthenticationParameters(
        0,
        KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL
      )
    } else {
      @Suppress("DEPRECATION")
      spec.setUserAuthenticationValidityDurationSeconds(VALID_SECONDS)
    }
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
    generator.init(spec.build())
    return generator.generateKey()
  }

  private fun authenticate(
    invoke: Invoke,
    title: String,
    prepare: (Cipher) -> Unit,
    use: (Cipher) -> JSObject
  ) {
    activity.runOnUiThread {
      try {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        if (perUse) prepare(cipher)
        val prompt = BiometricPrompt(
          activity as FragmentActivity,
          ContextCompat.getMainExecutor(activity),
          object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
              try {
                val ready = if (perUse) result.cryptoObject?.cipher ?: cipher else cipher.also(prepare)
                invoke.resolve(use(ready))
              } catch (e: Exception) {
                invoke.reject(explain(e))
              }
            }

            override fun onAuthenticationError(code: Int, message: CharSequence) {
              invoke.reject(
                when (code) {
                  BiometricPrompt.ERROR_USER_CANCELED,
                  BiometricPrompt.ERROR_NEGATIVE_BUTTON,
                  BiometricPrompt.ERROR_CANCELED -> "Not unlocked."
                  else -> message.toString()
                }
              )
            }
          }
        )
        val info = BiometricPrompt.PromptInfo.Builder()
          .setTitle(title)
          .setAllowedAuthenticators(allowed)
          .build()
        if (perUse) prompt.authenticate(info, BiometricPrompt.CryptoObject(cipher)) else prompt.authenticate(info)
      } catch (e: Exception) {
        invoke.reject(explain(e))
      }
    }
  }

  private fun explain(e: Exception): String =
    when (e) {
      is KeyPermanentlyInvalidatedException -> GONE
      is IllegalStateException -> e.message ?: GONE
      else -> "The device keystore refused: " + (e.message ?: e.javaClass.simpleName)
    }

  companion object {
    private const val KEYSTORE = "AndroidKeyStore"
    private const val ALIAS = "topdrawer.store.v1"
    private const val IV_BYTES = 12
    // The Rust side speaks base64url without padding.
    private const val B64 = Base64.NO_WRAP or Base64.URL_SAFE or Base64.NO_PADDING
    private const val VALID_SECONDS = 10
    private const val GONE =
      "This device can no longer open its store: its screen lock was removed or reset since Top Drawer was set up. " +
        "The data has to come back from a backup or from another device."
  }
}
