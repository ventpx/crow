#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "glyph_masks_shader.h"

bool winc_metal_blend_glyph_masks(
    uint32_t *pixels, uint32_t width, uint32_t height, uint32_t tiles_x,
    const void *glyphs, size_t glyph_bytes, const uint8_t *masks, size_t mask_bytes,
    const uint32_t *offsets, size_t offset_count, const uint32_t *indices, size_t index_count
) {
    @autoreleasepool {
        static id<MTLDevice> device;
        static id<MTLComputePipelineState> pipeline;
        static id<MTLCommandQueue> queue;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            device = MTLCreateSystemDefaultDevice();
            if (!device) {
                fprintf(stderr, "winc: Metal glyph compositor unavailable, using CPU (no Metal device)\n");
                return;
            }
            NSError *error = nil;
            NSString *source = [NSString stringWithUTF8String:glyph_masks_shader];
            id<MTLLibrary> library = [device newLibraryWithSource:source options:nil error:&error];
            id<MTLFunction> function = [library newFunctionWithName:@"blend_glyph_masks"];
            if (function) {
                pipeline = [device newComputePipelineStateWithFunction:function error:&error];
                queue = [device newCommandQueue];
            }
            if (!pipeline || !queue) {
                const char *detail = error.localizedDescription.UTF8String;
                fprintf(stderr, "winc: Metal glyph compositor unavailable, using CPU (%s)\n",
                        detail ? detail : "pipeline setup failed");
            }
        });
        if (!pipeline || !queue) {
            return false;
        }

        const size_t pixel_bytes = (size_t)width * height * sizeof(*pixels);
        id<MTLBuffer> output = [device newBufferWithBytes:pixels length:pixel_bytes options:MTLResourceStorageModeShared];
        id<MTLBuffer> draws = [device newBufferWithBytes:glyphs length:glyph_bytes options:MTLResourceStorageModeShared];
        id<MTLBuffer> coverage = [device newBufferWithBytes:masks length:mask_bytes options:MTLResourceStorageModeShared];
        id<MTLBuffer> ranges = [device newBufferWithBytes:offsets length:offset_count * sizeof(*offsets) options:MTLResourceStorageModeShared];
        id<MTLBuffer> items = [device newBufferWithBytes:indices length:index_count * sizeof(*indices) options:MTLResourceStorageModeShared];
        id<MTLCommandBuffer> command = [queue commandBuffer];
        if (!output || !draws || !coverage || !ranges || !items || !command) {
            return false;
        }

        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) {
            return false;
        }
        const uint32_t frame[4] = {width, height, tiles_x, 0};
        [encoder setComputePipelineState:pipeline];
        [encoder setBuffer:output offset:0 atIndex:0];
        [encoder setBuffer:draws offset:0 atIndex:1];
        [encoder setBuffer:coverage offset:0 atIndex:2];
        [encoder setBuffer:ranges offset:0 atIndex:3];
        [encoder setBuffer:items offset:0 atIndex:4];
        [encoder setBytes:frame length:sizeof(frame) atIndex:5];
        NSUInteger threads = pipeline.threadExecutionWidth;
        NSUInteger rows = MIN(4, pipeline.maxTotalThreadsPerThreadgroup / threads);
        [encoder dispatchThreadgroups:MTLSizeMake((width + threads - 1) / threads, (height + rows - 1) / rows, 1)
                threadsPerThreadgroup:MTLSizeMake(threads, rows, 1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted) {
            return false;
        }
        memcpy(pixels, output.contents, pixel_bytes);
        return true;
    }
}
