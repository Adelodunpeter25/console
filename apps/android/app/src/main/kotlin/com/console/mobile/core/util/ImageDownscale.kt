package com.console.mobile.core.util

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.media.ExifInterface
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

private const val MAX_SIDE_PX = 2_000
private const val MAX_IMAGE_BYTES = 1_500_000
private const val JPEG_QUALITY = 85
private const val ALPHA_SAMPLES = 64

class EncodedImage(
    val bytes: ByteArray,
    val mimeType: String,
)

/**
 * A version of [bytes] no longer than 2000 px a side, for a photo that would
 * take minutes to upload and that no model reads at full size. Returned as it
 * was when it is small already, animated, or gets no smaller. Heavy work: call
 * it off the main thread.
 */
fun downscaleForUpload(
    bytes: ByteArray,
    mimeType: String,
): EncodedImage {
    val original = EncodedImage(bytes, mimeType)
    if (mimeType == "image/gif" || isAnimated(bytes)) return original
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    val longest = maxOf(bounds.outWidth, bounds.outHeight)
    if (longest <= 0 || (longest <= MAX_SIDE_PX && bytes.size <= MAX_IMAGE_BYTES)) return original
    return try {
        encodeSmaller(bytes, longest)?.takeIf { it.bytes.size < bytes.size } ?: original
    } catch (_: OutOfMemoryError) {
        original
    }
}

private fun encodeSmaller(
    bytes: ByteArray,
    longest: Int,
): EncodedImage? {
    // Decode at the smallest power-of-two reduction that still leaves enough
    // pixels, so a 50 MP photo never sits in memory at full size.
    var sample = 1
    while (longest / (sample * 2) >= MAX_SIDE_PX) sample *= 2
    val options = BitmapFactory.Options().apply { inSampleSize = sample }
    val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    val scale = minOf(1f, MAX_SIDE_PX.toFloat() / maxOf(decoded.width, decoded.height))
    val matrix = exifMatrix(bytes)
    matrix.postScale(scale, scale)
    val upright = Bitmap.createBitmap(decoded, 0, 0, decoded.width, decoded.height, matrix, true)
    if (upright !== decoded) decoded.recycle()
    try {
        if (!hasTransparency(upright)) return compress(upright, Bitmap.CompressFormat.JPEG, "image/jpeg")
        val png = compress(upright, Bitmap.CompressFormat.PNG, "image/png")
        if (png != null && png.bytes.size <= MAX_IMAGE_BYTES) return png
        // JPEG has no transparency; clear areas would come out black.
        val flat = Bitmap.createBitmap(upright.width, upright.height, Bitmap.Config.ARGB_8888)
        try {
            val canvas = Canvas(flat)
            canvas.drawColor(Color.WHITE)
            canvas.drawBitmap(upright, 0f, 0f, null)
            return compress(flat, Bitmap.CompressFormat.JPEG, "image/jpeg")
        } finally {
            flat.recycle()
        }
    } finally {
        upright.recycle()
    }
}

private fun compress(
    bitmap: Bitmap,
    format: Bitmap.CompressFormat,
    mimeType: String,
): EncodedImage? {
    val out = ByteArrayOutputStream()
    return if (bitmap.compress(format, JPEG_QUALITY, out)) EncodedImage(out.toByteArray(), mimeType) else null
}

/** Screenshots carry an alpha channel they never use, so look at the pixels. */
private fun hasTransparency(bitmap: Bitmap): Boolean {
    if (!bitmap.hasAlpha()) return false
    for (row in 0 until ALPHA_SAMPLES) {
        for (column in 0 until ALPHA_SAMPLES) {
            val x = (bitmap.width - 1) * column / (ALPHA_SAMPLES - 1)
            val y = (bitmap.height - 1) * row / (ALPHA_SAMPLES - 1)
            if (bitmap.getPixel(x, y) ushr 24 < 250) return true
        }
    }
    return false
}

/** Turns the stored pixels the way the camera was held; a re-encoded file has no EXIF to say so. */
fun exifMatrix(bytes: ByteArray): Matrix {
    val orientation =
        try {
            ExifInterface(ByteArrayInputStream(bytes)).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        } catch (_: Exception) {
            ExifInterface.ORIENTATION_NORMAL
        }
    val matrix = Matrix()
    when (orientation) {
        ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> {
            matrix.postScale(-1f, 1f)
        }

        ExifInterface.ORIENTATION_ROTATE_180 -> {
            matrix.postRotate(180f)
        }

        ExifInterface.ORIENTATION_FLIP_VERTICAL -> {
            matrix.postScale(1f, -1f)
        }

        ExifInterface.ORIENTATION_TRANSPOSE -> {
            matrix.postRotate(90f)
            matrix.postScale(-1f, 1f)
        }

        ExifInterface.ORIENTATION_ROTATE_90 -> {
            matrix.postRotate(90f)
        }

        ExifInterface.ORIENTATION_TRANSVERSE -> {
            matrix.postRotate(270f)
            matrix.postScale(-1f, 1f)
        }

        ExifInterface.ORIENTATION_ROTATE_270 -> {
            matrix.postRotate(270f)
        }
    }
    return matrix
}

/** An animated WebP or PNG, which re-encoding would reduce to one frame. */
private fun isAnimated(bytes: ByteArray): Boolean {
    val head = String(bytes, 0, minOf(bytes.size, 4_096), Charsets.ISO_8859_1)
    val webp = head.startsWith("RIFF") && head.startsWith("WEBP", 8)
    val png = head.startsWith("PNG", 1)
    return (webp && "ANIM" in head) || (png && head.substringBefore("IDAT").contains("acTL"))
}
