/* Compare decoded sRGB pixels, independent of PNG compression and metadata. */
#include <CoreGraphics/CoreGraphics.h>
#include <ImageIO/ImageIO.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static CGContextRef decode(const char *path) {
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(NULL, (const UInt8 *)path, strlen(path), false);
    CGImageSourceRef source = CGImageSourceCreateWithURL(url, NULL);
    CFRelease(url);
    if (!source) return NULL;
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return NULL;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, w * 4, space,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (ctx) CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
    CGImageRelease(image);
    return ctx;
}

int main(int argc, char **argv) {
    if (argc != 4) return 2;
    CGContextRef a = decode(argv[1]), b = decode(argv[2]);
    if (!a || !b) return 2;
    size_t w = CGBitmapContextGetWidth(a), h = CGBitmapContextGetHeight(a);
    if (w != CGBitmapContextGetWidth(b) || h != CGBitmapContextGetHeight(b)) return 1;
    unsigned char *left = CGBitmapContextGetData(a), *right = CGBitmapContextGetData(b);
    size_t changed = 0, minx = w, miny = h, maxx = 0, maxy = 0;
    for (size_t i = 0; i < w*h; i++) {
        for (int c = 0; c < 4; c++) {
            if (abs(left[i*4+c] - right[i*4+c]) <= 12) continue;
            changed++;
            size_t x = i % w, y = i / w;
            if (x < minx) minx = x;
            if (x > maxx) maxx = x;
            if (y < miny) miny = y;
            if (y > maxy) maxy = y;
            break;
        }
    }
    CGContextRelease(a);
    CGContextRelease(b);
    if (!changed) return 0;
    /* A narrow text insertion caret can blink independently of the app.
     * Other movement requires a documented per-case animation allowance. */
    if (maxx - minx < 4 && maxy - miny < 40) return 0;
    const size_t budget = strtoul(argv[3], NULL, 10);
    if (changed > budget) fprintf(stderr, "%s: %zu changed pixels at (%zu,%zu)-(%zu,%zu)\n",
                         argv[1], changed, minx, miny, maxx, maxy);
    return changed > budget;
}
