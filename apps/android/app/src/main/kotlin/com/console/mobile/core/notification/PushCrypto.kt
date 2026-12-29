package com.console.mobile.core.notification

import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.spec.ECGenParameterSpec
import java.security.spec.PKCS8EncodedKeySpec
import java.security.spec.X509EncodedKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * The phone's half of the server's push sealing: P-256 ECDH, HKDF-SHA256 and
 * AES-256-GCM over `ephemeral point(65) | nonce(12) | ciphertext`.
 */
object PushCrypto {
    private const val POINT_BYTES = 65
    private const val NONCE_BYTES = 12

    /** The fixed X.509 wrapping Java needs around a raw P-256 point. */
    private val SPKI_PREFIX =
        "3059301306072a8648ce3d020106082a8648ce3d030107034200".chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    /** A new pair as (private PKCS#8, public point), both base64. */
    fun newKeyPair(): Pair<String, String> {
        val pair = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
        val base64 = Base64.getEncoder()
        return base64.encodeToString(pair.private.encoded) to
            base64.encodeToString(
                pair.public.encoded
                    .takeLast(POINT_BYTES)
                    .toByteArray(),
            )
    }

    fun open(
        privateKey: String,
        box: String,
    ): String {
        val bytes = Base64.getDecoder().decode(box)
        val factory = KeyFactory.getInstance("EC")
        val agreement = KeyAgreement.getInstance("ECDH")
        agreement.init(factory.generatePrivate(PKCS8EncodedKeySpec(Base64.getDecoder().decode(privateKey))))
        agreement.doPhase(factory.generatePublic(X509EncodedKeySpec(SPKI_PREFIX + bytes.copyOfRange(0, POINT_BYTES))), true)

        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(ByteArray(32), "HmacSHA256"))
        val prk = mac.doFinal(agreement.generateSecret())
        mac.init(SecretKeySpec(prk, "HmacSHA256"))
        mac.update("console-push-v1".toByteArray())
        val key = mac.doFinal(byteArrayOf(1))

        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        val start = POINT_BYTES + NONCE_BYTES
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, bytes, POINT_BYTES, NONCE_BYTES))
        return String(cipher.doFinal(bytes, start, bytes.size - start))
    }
}
