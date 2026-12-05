/* A C application owns the oscillator, bytecode, program storage, and audio. */
#include "wavegraph_dsp.h"
#include <stdio.h>

typedef struct {
    float phase;
    float level;
} Oscillator;

static void oscillator(void *user, const WgDspContext *context)
{
    Oscillator *voice = user;
    size_t next_event = 0;
    for (size_t frame = 0;; ++frame) {
        while (next_event < context->event_count &&
               context->events[next_event].frame == frame) {
            /* The application defines the payload, here a borrowed float. */
            voice->level = *(const float *)context->events[next_event++].message;
        }
        if (frame == context->frames) {
            break; /* Also delivers frame-zero events when frames == 0. */
        }
        context->outputs[0][frame] = voice->phase * voice->level;
        voice->phase += 0.25f;
        if (voice->phase >= 1.0f) {
            voice->phase -= 2.0f;
        }
    }
}

int main(void)
{
    if (wg_dsp_abi_version() != WG_DSP_ABI_VERSION) {
        fputs("WaveGraph C ABI version mismatch\n", stderr);
        return EXIT_FAILURE;
    }

    /* Keep these immutable until the program is deinitialized. */
    static const uint8_t code[] = {
        1,             /* bytecode version */
        1, 0, 0, 1,    /* call oscillator 0 -> bus 0 */
        2, 0, 64,      /* bus 0 at half gain -> bus 1 */
        3, 0, 1        /* mix buses 0 and 1 -> bus 2 */
    };
    const size_t size = wg_dsp_program_size();
    void *storage = aligned_alloc(wg_dsp_program_align(), size);
    WgDspProgram *program = NULL;
    if (storage == NULL) {
        return EXIT_FAILURE;
    }
    wg_dsp_status status = wg_dsp_program_init(storage, size, code, sizeof(code), &program);
    if (status != WG_DSP_STATUS_OK) {
        fprintf(stderr, "Program initialization failed: %d\n", (int)status);
        free(storage);
        return EXIT_FAILURE;
    }

    Oscillator voice = {.phase = -1.0f, .level = 0.0f};
    static const uint8_t inlets[] = {WG_DSP_MESSAGE};
    static const uint8_t outlets[] = {WG_DSP_SIGNAL};
    const WgDspProcessor processor = {
        .user = &voice,
        .inlets = inlets,
        .inlet_count = 1,
        .outlets = outlets,
        .outlet_count = 1,
        .process = oscillator
    };
    const float level = 0.5f;
    const WgDspEvent event = {.frame = 1, .port = 0, .message = &level};
    const WgDspEvents events = {.data = &event, .len = 1};
    float samples[3 * 5] = {0}; /* Bus-major planes; initialize before borrowing. */
    const size_t block_sizes[] = {3, 5};
    int result = EXIT_SUCCESS;
    for (size_t block = 0; block < 2; ++block) {
        const size_t frames = block_sizes[block];
        const WgDspRender render = {
            .processors = &processor,
            .processor_count = 1,
            .samples = samples,
            .sample_count = sizeof(samples) / sizeof(samples[0]),
            .frames = frames,
            .events = block == 0 ? &events : NULL,
            .event_list_count = block == 0 ? 1 : 0
        };
        status = wg_dsp_render_f32(program, &render);
        if (status != WG_DSP_STATUS_OK) {
            fprintf(stderr, "Rendering failed: %d\n", (int)status);
            result = EXIT_FAILURE;
            break;
        }
        printf("%zu frames:", frames);
        for (size_t frame = 0; frame < frames; ++frame) {
            printf(" %.3f", (double)samples[2 * frames + frame]);
        }
        putchar('\n');
    }
    if (wg_dsp_program_deinit(program) != WG_DSP_STATUS_OK) {
        result = EXIT_FAILURE;
    }
    free(storage);
    return result;
}
