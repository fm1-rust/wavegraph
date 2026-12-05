/* Compile a patch, run it headless, and control it over a socketpair. */
#define _POSIX_C_SOURCE 200809L
#include "wavegraph.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

static const uint8_t source[] =
    "node bass tb303 ch=1\n"
    "output left bass.out\n"
    "output right bass.out\n";

static void fail(const char *detail) {
    fprintf(stderr, "%s\n", detail);
    exit(EXIT_FAILURE);
}

static void check(WavegraphStatus status) {
    if (status != WAVEGRAPH_OK)
        fail(wavegraph_last_error());
}

static void open_pair(int sockets[2]) {
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets) < 0) {
        perror("socketpair");
        exit(EXIT_FAILURE);
    }
}

static void send_bytes(int fd, const uint8_t *bytes, size_t len) {
    while (len > 0) {
        ssize_t n = write(fd, bytes, len);
        if (n <= 0)
            fail("could not write to the host");
        bytes += n;
        len -= (size_t)n;
    }
}

/* WaveGraph Remote v1 wraps each MIDI message with a one-byte length. */
enum { QUERY = 1, NODE = 3, CODE = 4, END = 5, ERROR = 6, SHUTDOWN = 7 };

static void request(int fd, uint8_t kind) {
    uint8_t frame[] = {12, 0xf0, 0x7d, 'W', 'G', 1, kind, 1, 0, 0, 0, 0, 0xf7};
    send_bytes(fd, frame, sizeof frame);
}

static void query_graph(int fd) {
    uint8_t frame[UINT8_MAX], len;
    unsigned int nodes = 0;
    bool has_code = false;
    request(fd, QUERY);
    for (;;) {
        if (recv(fd, &len, 1, MSG_WAITALL) != 1 || len < 12 ||
            recv(fd, frame, len, MSG_WAITALL) != len ||
            memcmp(frame, "\xf0\x7dWG\x01", 5) != 0 ||
            memcmp(frame + 6, "\x01\0\0\0\0", 5) != 0 || frame[len - 1] != 0xf7)
            fail("invalid graph response");
        switch (frame[5]) {
        case NODE:
            nodes++;
            break;
        case CODE:
            has_code = true;
            break;
        case END:
            if (nodes != 1 || !has_code)
                fail("expected the compiled single-node bass patch");
            return;
        case ERROR:
            /* NotReady is possible until the first output block is accepted. */
            if (len != 14 || frame[11] != 0 || frame[12] != 2)
                fail("host rejected graph query");
            nanosleep(&(struct timespec){.tv_nsec = 1000000}, NULL);
            request(fd, QUERY);
            break;
        }
    }
}

int main(void) {
    alarm(15);
    WavegraphPatch *patch = NULL;
    WavegraphHost *host = NULL;
    int sockets[2];
    if (wavegraph_compile((const uint8_t *)"?", 1, &patch) != WAVEGRAPH_INVALID_PATCH ||
        patch != NULL || *wavegraph_last_error() == '\0')
        fail("expected a compiler diagnostic");

    check(wavegraph_compile(source, sizeof source - 1, &patch));
    open_pair(sockets);
    check(wavegraph_host_start(sockets[0], patch, 122, true, &host));
    close(sockets[0]); /* The host has its own descriptor. */

    /* Rejected descriptors also remain caller-owned. */
    int pipes[2];
    WavegraphHost *rejected = host;
    if (pipe(pipes) < 0)
        fail("could not open pipe");
    if (wavegraph_host_start(pipes[0], patch, 122, true, &rejected) != WAVEGRAPH_INVALID_ARGUMENT ||
        rejected != NULL || close(pipes[0]) != 0)
        fail("expected the caller to retain its rejected pipe");
    close(pipes[1]);
    wavegraph_patch_free(patch); /* The host also owns its copy of the patch. */

    const uint8_t stop[] = {1, 0xfc}; /* MIDI Stop pauses playback. */
    send_bytes(sockets[1], stop, sizeof stop);
    query_graph(sockets[1]);
    request(sockets[1], SHUTDOWN);
    uint8_t byte;
    if (read(sockets[1], &byte, 1) != 0)
        fail("expected EOF after remote shutdown");
    close(sockets[1]);
    check(wavegraph_host_shutdown(&host, 5000));

    /* Source can also be passed directly. A zero deadline polls for completion. */
    open_pair(sockets);
    check(wavegraph_host_start_source(sockets[0], source, sizeof source - 1, 122, true, &host));
    close(sockets[0]);
    WavegraphStatus status = wavegraph_host_shutdown(&host, 0);
    if (status == WAVEGRAPH_TIMEOUT && host != NULL)
        status = wavegraph_host_shutdown(&host, 5000);
    check(status);
    if (host != NULL || read(sockets[1], &byte, 1) != 0)
        fail("expected a released host and a closed socket");
    close(sockets[1]);
    check(wavegraph_host_shutdown(&host, 0)); /* Shutting down a cleared slot succeeds. */
    return EXIT_SUCCESS;
}
