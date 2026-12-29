package tubcal.core

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Passwords and sign-ins, sealed before they're written down. The key is made in the
 * phone's own keystore and can't be read out of it, by Tubcal or anybody else, so a
 * copy of Tubcal's files opens nowhere else.
 */
object Sealed {
    private const val NAME = "tubcal"
    private const val HOW = "AES/GCM/NoPadding"

    private fun key(make: Boolean): SecretKey? = synchronized(this) {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(NAME, null) as? SecretKey) ?: if (!make) null else KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT).setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build(),
            )
            generateKey()
        }
    }

    fun seal(secret: String): String? = try {
        val c = Cipher.getInstance(HOW).apply { init(Cipher.ENCRYPT_MODE, key(true)) }
        val sealed = c.doFinal(secret.toByteArray())
        Base64.encodeToString(byteArrayOf(c.iv.size.toByte()) + c.iv + sealed, Base64.NO_WRAP)
    } catch (e: Exception) {
        Log.e("tubcal", "sealing", e)
        null
    }

    fun open(sealed: String): String? = try {
        val b = Base64.decode(sealed, Base64.NO_WRAP)
        val n = b[0].toInt()
        val c = Cipher.getInstance(HOW).apply { init(Cipher.DECRYPT_MODE, key(false), GCMParameterSpec(128, b, 1, n)) }
        String(c.doFinal(b, 1 + n, b.size - 1 - n))
    } catch (e: Exception) {
        Log.e("tubcal", "unsealing", e)
        null
    }
}
