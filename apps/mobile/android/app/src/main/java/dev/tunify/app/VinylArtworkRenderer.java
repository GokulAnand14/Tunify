package dev.tunify.app;

import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.SweepGradient;
import android.graphics.Typeface;
import androidx.annotation.Nullable;

public final class VinylArtworkRenderer {
    public static final int ART_SIZE_PX = 512;

    private static final int COLOR_DECK_BG = Color.parseColor("#121316");
    private static final int COLOR_SURFACE = Color.parseColor("#181A1F");
    private static final int COLOR_SURFACE_HI = Color.parseColor("#21242B");
    private static final int COLOR_CRIMSON = Color.parseColor("#EB3223");
    private static final int COLOR_TEXT = Color.parseColor("#F2EFE9");

    private VinylArtworkRenderer() {}

    public static Bitmap renderVinylPlatter(@Nullable Bitmap albumArt, @Nullable String titleHint) {
        int size = ART_SIZE_PX;
        Bitmap out = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(out);
        float cx = size / 2f;
        float cy = size / 2f;
        float discR = size * 0.435f;

        // 1. Deck background
        canvas.drawColor(COLOR_DECK_BG);

        // 2. Crimson aura behind platter (matches .vinyl-aura)
        Paint auraPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        auraPaint.setShader(new RadialGradient(
            cx,
            cy,
            size * 0.49f,
            new int[] {
                Color.argb(92, 235, 50, 35),
                Color.argb(32, 235, 50, 35),
                Color.TRANSPARENT
            },
            new float[] { 0.42f, 0.72f, 1.0f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(cx, cy, size * 0.49f, auraPaint);

        // 3. Drop shadow ring around platter
        Paint shadowPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        shadowPaint.setShader(new RadialGradient(
            cx,
            cy + size * 0.015f,
            discR * 1.12f,
            new int[] { Color.argb(180, 0, 0, 0), Color.TRANSPARENT },
            new float[] { 0.78f, 1.0f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(cx, cy + size * 0.015f, discR * 1.12f, shadowPaint);

        // 4. Vinyl disc body (#111216 -> #09090b -> #16181f)
        Paint discPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        discPaint.setShader(new RadialGradient(
            cx,
            cy,
            discR,
            new int[] {
                Color.parseColor("#111216"),
                Color.parseColor("#09090B"),
                Color.parseColor("#16181F")
            },
            new float[] { 0.0f, 0.65f, 1.0f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(cx, cy, discR, discPaint);

        // 5. Concentric micro-grooves
        Paint groovePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        groovePaint.setStyle(Paint.Style.STROKE);
        float grooveStart = discR * 0.445f;
        float grooveEnd = discR * 0.945f;
        int idx = 0;
        for (float r = grooveStart; r <= grooveEnd; r += 5.2f) {
            boolean majorBand = (idx % 9) == 0;
            groovePaint.setStrokeWidth(majorBand ? 1.5f : 0.9f);
            groovePaint.setColor(
                majorBand ? Color.argb(24, 255, 255, 255) : Color.argb(11, 255, 255, 255)
            );
            canvas.drawCircle(cx, cy, r, groovePaint);
            idx++;
        }

        // 6. Specular sheen sweep rotated ~35 deg (matches .vinyl-sheen)
        Paint sheenPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        SweepGradient sweep = new SweepGradient(
            cx,
            cy,
            new int[] {
                Color.TRANSPARENT,
                Color.argb(46, 255, 255, 255),
                Color.TRANSPARENT,
                Color.argb(32, 255, 255, 255),
                Color.TRANSPARENT
            },
            new float[] { 0.0f, 0.08f, 0.22f, 0.58f, 0.72f }
        );
        Matrix sweepMatrix = new Matrix();
        sweepMatrix.setRotate(35f, cx, cy);
        sweep.setLocalMatrix(sweepMatrix);
        sheenPaint.setShader(sweep);
        canvas.save();
        Path discClip = new Path();
        discClip.addCircle(cx, cy, discR, Path.Direction.CW);
        canvas.clipPath(discClip);
        canvas.drawCircle(cx, cy, discR, sheenPaint);
        canvas.restore();

        // 7. Outer rim highlight + crimson groove ring
        Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        rimPaint.setStyle(Paint.Style.STROKE);
        rimPaint.setStrokeWidth(2.2f);
        rimPaint.setColor(Color.argb(38, 255, 255, 255));
        canvas.drawCircle(cx, cy, discR - 1.2f, rimPaint);

        Paint accentRingPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        accentRingPaint.setStyle(Paint.Style.STROKE);
        accentRingPaint.setStrokeWidth(2.6f);
        accentRingPaint.setColor(Color.argb(165, 235, 50, 35));
        canvas.drawCircle(cx, cy, discR * 0.962f, accentRingPaint);

        // 8. Dark label collar + signature #EB3223 crimson label bezel
        Paint collarPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        collarPaint.setColor(Color.parseColor("#0C0D10"));
        canvas.drawCircle(cx, cy, discR * 0.435f, collarPaint);

        Paint labelRingPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        labelRingPaint.setColor(COLOR_CRIMSON);
        canvas.drawCircle(cx, cy, discR * 0.405f, labelRingPaint);

        // 9. Circular center artwork (or bespoke noir label)
        float artR = discR * 0.362f;
        if (albumArt != null && !albumArt.isRecycled()) {
            drawCircularBitmap(canvas, albumArt, cx, cy, artR);
        } else {
            Paint fallbackLabel = new Paint(Paint.ANTI_ALIAS_FLAG);
            fallbackLabel.setShader(new RadialGradient(
                cx,
                cy,
                artR,
                new int[] { COLOR_SURFACE_HI, COLOR_SURFACE },
                null,
                Shader.TileMode.CLAMP
            ));
            canvas.drawCircle(cx, cy, artR, fallbackLabel);

            String glyph = extractMonogram(titleHint);
            Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            textPaint.setColor(COLOR_TEXT);
            textPaint.setTextSize(artR * 0.76f);
            textPaint.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD));
            textPaint.setTextAlign(Paint.Align.CENTER);
            Paint.FontMetrics fm = textPaint.getFontMetrics();
            float textY = cy - (fm.ascent + fm.descent) / 2f;
            canvas.drawText(glyph, cx, textY, textPaint);
        }

        // 10. Brushed metal center spindle + pinhole (matches .spindle)
        float spindleR = discR * 0.068f;
        Paint spindlePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        spindlePaint.setShader(new RadialGradient(
            cx - spindleR * 0.25f,
            cy - spindleR * 0.25f,
            spindleR,
            new int[] { Color.parseColor("#3B3F4A"), Color.parseColor("#0F1013") },
            new float[] { 0.0f, 0.85f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(cx, cy, spindleR, spindlePaint);

        Paint spindleRim = new Paint(Paint.ANTI_ALIAS_FLAG);
        spindleRim.setStyle(Paint.Style.STROKE);
        spindleRim.setStrokeWidth(2.4f);
        spindleRim.setColor(Color.argb(128, 255, 255, 255));
        canvas.drawCircle(cx, cy, spindleR, spindleRim);

        Paint pinhole = new Paint(Paint.ANTI_ALIAS_FLAG);
        pinhole.setColor(Color.parseColor("#07080A"));
        canvas.drawCircle(cx, cy, spindleR * 0.34f, pinhole);

        return out;
    }

    public static Bitmap renderVinylSleeve(@Nullable Bitmap coverArt, @Nullable String titleHint) {
        int size = ART_SIZE_PX;
        Bitmap out = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(out);

        canvas.drawColor(COLOR_DECK_BG);

        // Ambient glow behind sleeve + peeking vinyl
        Paint glow = new Paint(Paint.ANTI_ALIAS_FLAG);
        glow.setShader(new RadialGradient(
            size * 0.56f,
            size * 0.5f,
            size * 0.52f,
            new int[] { Color.argb(66, 235, 50, 35), Color.TRANSPARENT },
            new float[] { 0.2f, 1.0f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawRect(0, 0, size, size, glow);

        // Peeking vinyl on right side (matches CrateShelf .vinyl-peek)
        float discCx = size * 0.675f;
        float discCy = size * 0.5f;
        float discR = size * 0.295f;

        Paint discPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        discPaint.setShader(new RadialGradient(
            discCx,
            discCy,
            discR,
            new int[] {
                Color.parseColor("#111216"),
                Color.parseColor("#09090B"),
                Color.parseColor("#181B22")
            },
            new float[] { 0.0f, 0.7f, 1.0f },
            Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(discCx, discCy, discR, discPaint);

        Paint groovePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        groovePaint.setStyle(Paint.Style.STROKE);
        groovePaint.setStrokeWidth(1f);
        groovePaint.setColor(Color.argb(18, 255, 255, 255));
        for (float r = discR * 0.45f; r <= discR * 0.94f; r += 5.5f) {
            canvas.drawCircle(discCx, discCy, r, groovePaint);
        }

        Paint discLabel = new Paint(Paint.ANTI_ALIAS_FLAG);
        discLabel.setColor(COLOR_CRIMSON);
        canvas.drawCircle(discCx, discCy, discR * 0.36f, discLabel);

        Paint discRim = new Paint(Paint.ANTI_ALIAS_FLAG);
        discRim.setStyle(Paint.Style.STROKE);
        discRim.setStrokeWidth(2f);
        discRim.setColor(Color.argb(42, 255, 255, 255));
        canvas.drawCircle(discCx, discCy, discR - 1f, discRim);

        // Sleeve card on left
        float left = size * 0.065f;
        float sleeveSize = size * 0.68f;
        float top = (size - sleeveSize) / 2f;
        float radius = 24f;
        RectF sleeveRect = new RectF(left, top, left + sleeveSize, top + sleeveSize);

        Paint shadowPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        shadowPaint.setColor(Color.argb(165, 0, 0, 0));
        RectF shadowRect = new RectF(
            sleeveRect.left + 8f,
            sleeveRect.top + 10f,
            sleeveRect.right + 12f,
            sleeveRect.bottom + 14f
        );
        canvas.drawRoundRect(shadowRect, radius, radius, shadowPaint);

        if (coverArt != null && !coverArt.isRecycled()) {
            drawRoundedBitmap(canvas, coverArt, sleeveRect, radius);
        } else {
            Paint cardPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            cardPaint.setShader(new LinearGradient(
                sleeveRect.left,
                sleeveRect.top,
                sleeveRect.right,
                sleeveRect.bottom,
                COLOR_SURFACE_HI,
                COLOR_DECK_BG,
                Shader.TileMode.CLAMP
            ));
            canvas.drawRoundRect(sleeveRect, radius, radius, cardPaint);

            // Signature crimson vertical spine bar
            Paint spinePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            spinePaint.setColor(COLOR_CRIMSON);
            canvas.save();
            Path clip = new Path();
            clip.addRoundRect(sleeveRect, radius, radius, Path.Direction.CW);
            canvas.clipPath(clip);
            canvas.drawRect(
                sleeveRect.left,
                sleeveRect.top,
                sleeveRect.left + 14f,
                sleeveRect.bottom,
                spinePaint
            );
            canvas.restore();

            String glyph = extractMonogram(titleHint);
            Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            textPaint.setColor(COLOR_TEXT);
            textPaint.setTextSize(sleeveSize * 0.36f);
            textPaint.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD));
            textPaint.setTextAlign(Paint.Align.CENTER);
            Paint.FontMetrics fm = textPaint.getFontMetrics();
            float textY = sleeveRect.centerY() - (fm.ascent + fm.descent) / 2f;
            canvas.drawText(glyph, sleeveRect.centerX() + 4f, textY, textPaint);
        }

        Paint borderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        borderPaint.setStyle(Paint.Style.STROKE);
        borderPaint.setStrokeWidth(2f);
        borderPaint.setColor(Color.argb(46, 242, 239, 233));
        canvas.drawRoundRect(sleeveRect, radius, radius, borderPaint);

        return out;
    }

    private static void drawCircularBitmap(Canvas canvas, Bitmap src, float cx, float cy, float radius) {
        BitmapShader shader = new BitmapShader(src, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        float targetDiameter = radius * 2f;
        float scale = Math.max(targetDiameter / src.getWidth(), targetDiameter / src.getHeight());
        float dx = cx - (src.getWidth() * scale) / 2f;
        float dy = cy - (src.getHeight() * scale) / 2f;
        Matrix matrix = new Matrix();
        matrix.setScale(scale, scale);
        matrix.postTranslate(dx, dy);
        shader.setLocalMatrix(matrix);

        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        paint.setShader(shader);
        canvas.drawCircle(cx, cy, radius, paint);
    }

    private static void drawRoundedBitmap(Canvas canvas, Bitmap src, RectF dest, float cornerRadius) {
        BitmapShader shader = new BitmapShader(src, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        float scale = Math.max(dest.width() / src.getWidth(), dest.height() / src.getHeight());
        float dx = dest.centerX() - (src.getWidth() * scale) / 2f;
        float dy = dest.centerY() - (src.getHeight() * scale) / 2f;
        Matrix matrix = new Matrix();
        matrix.setScale(scale, scale);
        matrix.postTranslate(dx, dy);
        shader.setLocalMatrix(matrix);

        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        paint.setShader(shader);
        canvas.drawRoundRect(dest, cornerRadius, cornerRadius, paint);
    }

    private static String extractMonogram(@Nullable String titleHint) {
        if (titleHint != null) {
            String trimmed = titleHint.trim();
            for (int i = 0; i < trimmed.length(); i++) {
                char c = trimmed.charAt(i);
                if (Character.isLetterOrDigit(c)) {
                    return String.valueOf(Character.toUpperCase(c));
                }
            }
        }
        return "T";
    }
}
