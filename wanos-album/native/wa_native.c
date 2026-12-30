/* Native helpers for wanos-album: thumbnail generation via stb_image.
 * SQLite itself is used directly from Rust through sqlite3.h FFI.
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define STB_IMAGE_IMPLEMENTATION
#define STBI_NO_HDR
#define STBI_NO_PIC
#define STBI_NO_PNM
#define STBI_NO_THREAD_LOCALS
#include "stb_image.h"

#define STB_IMAGE_WRITE_IMPLEMENTATION
#include "stb_image_write.h"

/* Read EXIF Orientation (1..8) from a JPEG buffer; returns 1 when absent/normal. */
static int wa_exif_orientation(const unsigned char *data, size_t len) {
    if (len < 12 || data[0] != 0xFF || data[1] != 0xD8) return 1;
    size_t pos = 2;
    while (pos + 4 <= len) {
        if (data[pos] != 0xFF) { pos++; continue; }
        unsigned char marker = data[pos + 1];
        pos += 2;
        if (marker == 0xD8 || marker == 0x01 || (marker >= 0xD0 && marker <= 0xD7)) continue;
        if (marker == 0xD9 || marker == 0xDA) break;
        if (pos + 2 > len) break;
        uint16_t seglen = (uint16_t)((data[pos] << 8) | data[pos + 1]);
        if (seglen < 2 || pos + seglen > len) break;
        if (marker == 0xE1 && pos + 12 <= len &&
            memcmp(data + pos + 2, "Exif\0\0", 6) == 0) {
            const unsigned char *tiff = data + pos + 8;
            size_t tlen = seglen - 8;
            if (tlen < 8) return 1;
            int little = (tiff[0] == 'I' && tiff[1] == 'I');
            int big = (tiff[0] == 'M' && tiff[1] == 'M');
            if (!little && !big) return 1;
            uint32_t ifd = little
                ? (uint32_t)(tiff[4] | (tiff[5] << 8) | (tiff[6] << 16) | (tiff[7] << 24))
                : (uint32_t)((tiff[4] << 24) | (tiff[5] << 16) | (tiff[6] << 8) | tiff[7]);
            if ((size_t)ifd + 2 > tlen) return 1;
            uint16_t count = little
                ? (uint16_t)(tiff[ifd] | (tiff[ifd + 1] << 8))
                : (uint16_t)((tiff[ifd] << 8) | tiff[ifd + 1]);
            size_t entry = (size_t)ifd + 2;
            for (uint16_t i = 0; i < count; i++, entry += 12) {
                if (entry + 12 > tlen) break;
                uint16_t tag = little
                    ? (uint16_t)(tiff[entry] | (tiff[entry + 1] << 8))
                    : (uint16_t)((tiff[entry] << 8) | tiff[entry + 1]);
                if (tag == 0x0112) {
                    uint16_t val = little
                        ? (uint16_t)(tiff[entry + 8] | (tiff[entry + 9] << 8))
                        : (uint16_t)((tiff[entry + 8] << 8) | tiff[entry + 9]);
                    return (val >= 1 && val <= 8) ? (int)val : 1;
                }
            }
            return 1;
        }
        pos += seglen;
    }
    return 1;
}

/* Apply EXIF orientation on an RGB image. Returns a newly allocated buffer. */
static unsigned char *wa_apply_orientation(const unsigned char *src, int w, int h, int ori, int *ow, int *oh) {
    if (ori == 1) {
        *ow = w; *oh = h;
        unsigned char *copy = (unsigned char *)malloc((size_t)w * h * 3);
        if (copy) memcpy(copy, src, (size_t)w * h * 3);
        return copy;
    }
    int swap = (ori >= 5 && ori <= 8);
    int nw = swap ? h : w;
    int nh = swap ? w : h;
    *ow = nw; *oh = nh;
    unsigned char *dst = (unsigned char *)malloc((size_t)nw * nh * 3);
    if (!dst) return NULL;
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            int nx = x, ny = y;
            switch (ori) {
                case 2: nx = w - 1 - x; ny = y; break;
                case 3: nx = w - 1 - x; ny = h - 1 - y; break;
                case 4: nx = x; ny = h - 1 - y; break;
                case 5: nx = y; ny = x; break;
                case 6: nx = h - 1 - y; ny = x; break;
                case 7: nx = h - 1 - y; ny = w - 1 - x; break;
                case 8: nx = y; ny = w - 1 - x; break;
                default: break;
            }
            const unsigned char *s = src + ((size_t)y * w + x) * 3;
            unsigned char *d = dst + ((size_t)ny * nw + nx) * 3;
            d[0] = s[0]; d[1] = s[1]; d[2] = s[2];
        }
    }
    return dst;
}

/* Area-average downscale of an RGB image. */
static unsigned char *wa_resize_rgb(const unsigned char *src, int sw, int sh, int dw, int dh) {
    size_t out_size = (size_t)dw * dh * 3;
    unsigned char *dst = (unsigned char *)malloc(out_size);
    if (!dst) return NULL;
    if (sw == dw && sh == dh) {
        memcpy(dst, src, out_size);
        return dst;
    }
    double sx = (double)sw / (double)dw;
    double sy = (double)sh / (double)dh;
    for (int y = 0; y < dh; y++) {
        double y0 = y * sy, y1 = (y + 1) * sy;
        int iy0 = (int)y0, iy1 = (int)ceil(y1);
        if (iy1 > sh) iy1 = sh;
        if (iy1 <= iy0) iy1 = iy0 + 1;
        for (int x = 0; x < dw; x++) {
            double x0 = x * sx, x1 = (x + 1) * sx;
            int ix0 = (int)x0, ix1 = (int)ceil(x1);
            if (ix1 > sw) ix1 = sw;
            if (ix1 <= ix0) ix1 = ix0 + 1;
            double r = 0, g = 0, b = 0;
            double area = (double)(ix1 - ix0) * (iy1 - iy0);
            for (int py = iy0; py < iy1; py++) {
                const unsigned char *row = src + ((size_t)py * sw + ix0) * 3;
                for (int px = ix0; px < ix1; px++, row += 3) {
                    r += row[0]; g += row[1]; b += row[2];
                }
            }
            unsigned char *d = dst + ((size_t)y * dw + x) * 3;
            d[0] = (unsigned char)(r / area + 0.5);
            d[1] = (unsigned char)(g / area + 0.5);
            d[2] = (unsigned char)(b / area + 0.5);
        }
    }
    return dst;
}

/* Generate a JPEG thumbnail/cached preview whose longest side is <= max_side.
 * Returns 0 on success, non-zero on failure.
 */
int wa_make_thumbnail(const char *src_path, const char *dst_path, int max_side, int quality) {
    if (!src_path || !dst_path || max_side < 16 || max_side > 4096) return 1;
    FILE *fp = fopen(src_path, "rb");
    if (!fp) return 2;
    if (fseek(fp, 0, SEEK_END) != 0) { fclose(fp); return 2; }
    long file_len = ftell(fp);
    if (file_len <= 0 || file_len > 120 * 1024 * 1024) { fclose(fp); return 2; }
    rewind(fp);
    size_t head_len = file_len < 131072 ? (size_t)file_len : 131072;
    unsigned char *head = (unsigned char *)malloc(head_len);
    if (!head) { fclose(fp); return 3; }
    size_t got = fread(head, 1, head_len, fp);
    fclose(fp);
    int ori = wa_exif_orientation(head, got);
    free(head);

    int w = 0, h = 0, channels = 0;
    unsigned char *raw = stbi_load(src_path, &w, &h, &channels, 3);
    if (!raw || w <= 0 || h <= 0) {
        if (raw) stbi_image_free(raw);
        return 4;
    }
    if ((int64_t)w * h > 120000000) {
        stbi_image_free(raw);
        return 5;
    }

    int ow = 0, oh = 0;
    unsigned char *oriented = wa_apply_orientation(raw, w, h, ori, &ow, &oh);
    stbi_image_free(raw);
    if (!oriented) return 3;

    int longest = ow > oh ? ow : oh;
    int nw = ow, nh = oh;
    if (longest > max_side) {
        double scale = (double)max_side / (double)longest;
        nw = (int)(ow * scale + 0.5);
        nh = (int)(oh * scale + 0.5);
        if (nw < 1) nw = 1;
        if (nh < 1) nh = 1;
    }
    unsigned char *resized = wa_resize_rgb(oriented, ow, oh, nw, nh);
    free(oriented);
    if (!resized) return 3;

    int ok = stbi_write_jpg(dst_path, nw, nh, 3, resized, quality);
    free(resized);
    return ok ? 0 : 6;
}

int wa_image_size(const char *src_path, int *w, int *h) {
    if (!src_path || !w || !h) return 1;
    int c = 0;
    return stbi_info(src_path, w, h, &c) ? 0 : 2;
}
