/*
 * Darky Android guest helper.
 *
 * Small static client installed inside the bundled Debian rootfs as
 * /usr/local/bin/darky. It forwards app-level commands (opening URLs,
 * clipboard access, storage refresh and wake locks) to the Darky process
 * over the Unix socket named by DARKY_ANDROID_SOCKET.
 */
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#define DEFAULT_SOCKET_PATH "/run/darky/am.sock"
#define MAX_RESPONSE_BYTES (32u * 1024u * 1024u)

struct buffer {
    char *data;
    size_t len;
    size_t cap;
};

static void buffer_free(struct buffer *buffer) {
    free(buffer->data);
    buffer->data = NULL;
    buffer->len = 0;
    buffer->cap = 0;
}

static int buffer_reserve(struct buffer *buffer, size_t extra) {
    if (extra > SIZE_MAX - buffer->len - 1) {
        return -1;
    }
    size_t needed = buffer->len + extra + 1;
    if (needed <= buffer->cap) {
        return 0;
    }
    size_t next = buffer->cap ? buffer->cap : 128;
    while (next < needed) {
        if (next > SIZE_MAX / 2) {
            next = needed;
            break;
        }
        next *= 2;
    }
    char *grown = realloc(buffer->data, next);
    if (!grown) {
        return -1;
    }
    buffer->data = grown;
    buffer->cap = next;
    return 0;
}

static int buffer_append(struct buffer *buffer, const char *data, size_t len) {
    if (buffer_reserve(buffer, len) != 0) {
        return -1;
    }
    memcpy(buffer->data + buffer->len, data, len);
    buffer->len += len;
    buffer->data[buffer->len] = '\0';
    return 0;
}

/*
 * The app-side parser understands POSIX-like shell words. Always wrapping an
 * argument in double quotes keeps spaces, newlines and quotes intact; only
 * backslash, double quote, dollar and backtick need escaping there.
 */
static int buffer_append_quoted(struct buffer *buffer, const char *arg) {
    if (buffer_append(buffer, "\"", 1) != 0) {
        return -1;
    }
    for (const unsigned char *cursor = (const unsigned char *)arg; *cursor;
         cursor++) {
        unsigned char value = *cursor;
        if (value == '\\' || value == '"' || value == '$' || value == '`') {
            char escaped[2] = {'\\', (char)value};
            if (buffer_append(buffer, escaped, sizeof(escaped)) != 0) {
                return -1;
            }
        } else {
            char literal = (char)value;
            if (buffer_append(buffer, &literal, 1) != 0) {
                return -1;
            }
        }
    }
    return buffer_append(buffer, "\"", 1);
}

static const char *base_name(const char *path) {
    const char *slash = strrchr(path, '/');
    return slash ? slash + 1 : path;
}

static int write_all(int fd, const char *data, size_t len) {
    size_t offset = 0;
    while (offset < len) {
        ssize_t written = write(fd, data + offset, len - offset);
        if (written < 0) {
            if (errno == EINTR) {
                continue;
            }
            return -1;
        }
        if (written == 0) {
            errno = EIO;
            return -1;
        }
        offset += (size_t)written;
    }
    return 0;
}

static int connect_helper(const char *path) {
    struct sockaddr_un address;
    memset(&address, 0, sizeof(address));
    address.sun_family = AF_UNIX;
    size_t path_len = strlen(path);
    if (path_len >= sizeof(address.sun_path)) {
        errno = ENAMETOOLONG;
        return -1;
    }
    memcpy(address.sun_path, path, path_len + 1);

    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        return -1;
    }
    while (connect(fd, (struct sockaddr *)&address, sizeof(address)) != 0) {
        if (errno == EINTR) {
            continue;
        }
        int saved = errno;
        close(fd);
        errno = saved;
        return -1;
    }
    return fd;
}

static void buffer_discard(struct buffer *buffer, size_t count) {
    if (count >= buffer->len) {
        buffer->len = 0;
        if (buffer->data) {
            buffer->data[0] = '\0';
        }
        return;
    }
    memmove(buffer->data, buffer->data + count, buffer->len - count);
    buffer->len -= count;
    buffer->data[buffer->len] = '\0';
}

static uint32_t read_be32(const char *data) {
    const unsigned char *bytes = (const unsigned char *)data;
    return ((uint32_t)bytes[0] << 24) | ((uint32_t)bytes[1] << 16) |
           ((uint32_t)bytes[2] << 8) | (uint32_t)bytes[3];
}

/*
 * Responses from newer app builds start with the "DKY1" magic followed by
 * big-endian exit code, stdout length and stderr length, then the two raw
 * byte streams. Older builds send "code\0stdout\0stderr", which is still
 * accepted for compatibility.
 */
static int parse_response(const struct buffer *response, int *exit_code,
                          const char **stdout_data, size_t *stdout_len,
                          const char **stderr_data, size_t *stderr_len) {
    if (response->len >= 4 && memcmp(response->data, "DKY1", 4) == 0) {
        if (response->len < 16) {
            return -1;
        }
        uint32_t code = read_be32(response->data + 4);
        uint32_t out_len = read_be32(response->data + 8);
        uint32_t err_len = read_be32(response->data + 12);
        if (code > 255) {
            return -1;
        }
        if ((uint64_t)out_len + (uint64_t)err_len > response->len - 16) {
            return -1;
        }
        *exit_code = (int)code;
        *stdout_data = response->data + 16;
        *stdout_len = (size_t)out_len;
        *stderr_data = response->data + 16 + (size_t)out_len;
        *stderr_len = (size_t)err_len;
        return 0;
    }

    const char *first_nul = memchr(response->data, '\0', response->len);
    if (first_nul == NULL) {
        return -1;
    }
    const char *second_nul =
        memchr(first_nul + 1, '\0', response->len - (size_t)(first_nul + 1 - response->data));
    if (second_nul == NULL) {
        return -1;
    }
    errno = 0;
    char *end = NULL;
    long code = strtol(response->data, &end, 10);
    if (errno != 0 || end != first_nul || code < 0 || code > 255) {
        return -1;
    }
    const char *out_data = first_nul + 1;
    size_t out_len = (size_t)(second_nul - out_data);
    const char *err_data = second_nul + 1;
    size_t err_len = response->len - (size_t)(err_data - response->data);
    *exit_code = (int)code;
    *stdout_data = out_data;
    *stdout_len = out_len;
    *stderr_data = err_data;
    *stderr_len = err_len;
    return 0;
}

static int progress_visible = 0;

static void clear_progress_line(void) {
    if (!progress_visible) {
        return;
    }
    static const char clear[] = "\r\033[2K";
    (void)write_all(STDERR_FILENO, clear, sizeof(clear) - 1);
    progress_visible = 0;
}

static void render_progress_line(uint32_t permille, const char *raw_label) {
    if (!isatty(STDERR_FILENO)) {
        return;
    }
    uint32_t percent = (permille + 5u) / 10u;
    if (percent > 100u) {
        percent = 100u;
    }
    char label[257];
    size_t label_len = 0;
    for (const unsigned char *cursor = (const unsigned char *)raw_label;
         *cursor && label_len < sizeof(label) - 1; cursor++) {
        unsigned char value = *cursor;
        label[label_len++] = (value >= 32 && value < 127) ? (char)value : ' ';
    }
    label[label_len] = '\0';

    int columns = 0;
    struct winsize size;
    if (ioctl(STDERR_FILENO, TIOCGWINSZ, &size) == 0) {
        columns = size.ws_col;
    }
    if (columns <= 0) {
        columns = 80;
    }
    if (columns > 400) {
        columns = 400;
    }
    /* Stay one cell short of the right edge so terminals never auto-wrap the
     * progress line; otherwise the next carriage return lands on the wrapped
     * row and leaves stale progress lines behind. */
    int line_budget = columns - 1;
    if (line_budget < 16) {
        line_budget = 16;
    }
    char percent_text[8];
    int percent_len = snprintf(percent_text, sizeof(percent_text), "%u%%",
                               (unsigned)percent);
    if (percent_len < 0) {
        percent_len = 0;
    }
    int overhead = 4 + percent_len; /* [] + two spaces + percent text */
    int min_bar = 8;
    int max_bar = 24;
    int max_label = line_budget - overhead - min_bar;
    if (max_label < 0) {
        max_label = 0;
    }
    if (label_len > (size_t)max_label) {
        label_len = (size_t)max_label;
        label[label_len] = '\0';
    }
    int bar_width = line_budget - overhead - (int)label_len;
    if (bar_width > max_bar) {
        bar_width = max_bar;
    }
    if (bar_width < min_bar) {
        bar_width = min_bar;
    }
    int filled = (int)(((uint64_t)permille * (uint64_t)bar_width + 500u) / 1000u);
    if (filled > bar_width) {
        filled = bar_width;
    }
    if (filled < 0) {
        filled = 0;
    }

    char line[512];
    size_t used = 0;
    static const char prefix[] = "\r\033[2K[";
    memcpy(line + used, prefix, sizeof(prefix) - 1);
    used += sizeof(prefix) - 1;
    for (int index = 0; index < bar_width; index++) {
        line[used++] = index < filled ? '#' : '-';
    }
    line[used++] = ']';
    line[used++] = ' ';
    memcpy(line + used, percent_text, (size_t)percent_len);
    used += (size_t)percent_len;
    line[used++] = ' ';
    memcpy(line + used, label, label_len);
    used += label_len;
    (void)write_all(STDERR_FILENO, line, used);
    progress_visible = 1;
}

/*
 * Streamed responses consist of zero or more DKYP progress frames followed by
 * one final DKY1 response frame. Legacy "code\0stdout\0stderr" responses are
 * still accepted when no framed progress was sent. Returns 0 on success, 1 on
 * I/O failure (errno set) and 2 on a malformed response.
 */
static int read_streamed_response(int fd, int *exit_code,
                                  struct buffer *stdout_buf,
                                  struct buffer *stderr_buf) {
    struct buffer raw = {0};
    int final_received = 0;
    int parse_failed = 0;
    while (!final_received && !parse_failed) {
        for (;;) {
            if (raw.len < 4) {
                break;
            }
            if (memcmp(raw.data, "DKYP", 4) == 0) {
                if (raw.len < 12) {
                    break;
                }
                uint32_t permille = read_be32(raw.data + 4);
                uint32_t label_len = read_be32(raw.data + 8);
                if (permille > 1000u || label_len > 1024u) {
                    parse_failed = 1;
                    break;
                }
                if (raw.len < 12 + (size_t)label_len) {
                    break;
                }
                char label[1025];
                memcpy(label, raw.data + 12, label_len);
                label[label_len] = '\0';
                render_progress_line(permille, label);
                buffer_discard(&raw, 12 + (size_t)label_len);
                continue;
            }
            if (memcmp(raw.data, "DKY1", 4) == 0) {
                if (raw.len < 16) {
                    break;
                }
                uint32_t code = read_be32(raw.data + 4);
                uint32_t out_len = read_be32(raw.data + 8);
                uint32_t err_len = read_be32(raw.data + 12);
                uint64_t total = (uint64_t)out_len + (uint64_t)err_len;
                if (code > 255u || total > MAX_RESPONSE_BYTES ||
                    total > SIZE_MAX - 16) {
                    parse_failed = 1;
                    break;
                }
                if (raw.len < 16 + (size_t)total) {
                    break;
                }
                clear_progress_line();
                if (buffer_append(stdout_buf, raw.data + 16, (size_t)out_len) != 0 ||
                    buffer_append(stderr_buf, raw.data + 16 + (size_t)out_len,
                                  (size_t)err_len) != 0) {
                    buffer_free(&raw);
                    errno = ENOMEM;
                    return 1;
                }
                *exit_code = (int)code;
                final_received = 1;
                break;
            }
            /* Legacy response: wait for EOF and parse the whole payload. */
            break;
        }
        if (final_received || parse_failed) {
            break;
        }
        char chunk[8192];
        ssize_t count = read(fd, chunk, sizeof(chunk));
        if (count < 0) {
            if (errno == EINTR) {
                continue;
            }
            buffer_free(&raw);
            clear_progress_line();
            return 1;
        }
        if (count == 0) {
            if (raw.len > 0) {
                int legacy_code = 0;
                const char *out_data = NULL;
                const char *err_data = NULL;
                size_t out_len = 0;
                size_t err_len = 0;
                if (parse_response(&raw, &legacy_code, &out_data, &out_len,
                                   &err_data, &err_len) == 0) {
                    clear_progress_line();
                    if (buffer_append(stdout_buf, out_data, out_len) != 0 ||
                        buffer_append(stderr_buf, err_data, err_len) != 0) {
                        buffer_free(&raw);
                        errno = ENOMEM;
                        return 1;
                    }
                    *exit_code = legacy_code;
                    final_received = 1;
                } else {
                    parse_failed = 1;
                }
            } else {
                parse_failed = 1;
            }
            break;
        }
        if ((size_t)count > MAX_RESPONSE_BYTES - raw.len) {
            errno = EFBIG;
            buffer_free(&raw);
            clear_progress_line();
            return 1;
        }
        if (buffer_append(&raw, chunk, (size_t)count) != 0) {
            errno = ENOMEM;
            buffer_free(&raw);
            clear_progress_line();
            return 1;
        }
    }
    buffer_free(&raw);
    if (parse_failed || !final_received) {
        clear_progress_line();
        return 2;
    }
    return 0;
}

int main(int argc, char **argv) {
    const char *program = argc > 0 && argv[0] && argv[0][0] ? base_name(argv[0])
                                                            : "darky";
    const char *command = NULL;
    int first_arg = 1;

    if (strcmp(program, "darky") == 0) {
        if (argc < 2) {
            fprintf(stderr,
                    "Darky helper: missing command (try: darky help)\n");
            return 2;
        }
        command = argv[1];
        first_arg = 2;
    } else if (strcmp(program, "xdg-open") == 0) {
        // Many CLI OAuth/login flows invoke xdg-open directly instead of
        // honoring $BROWSER. Route it through the same URL allowlist.
        command = "open-url";
        first_arg = 1;
    } else if (strncmp(program, "darky-", 6) == 0 && program[6] != '\0') {
        command = program + 6;
        first_arg = 1;
    } else {
        fprintf(stderr, "Darky helper: unsupported invocation name: %s\n",
                program);
        return 2;
    }

    struct buffer request = {0};
    if (buffer_append_quoted(&request, command) != 0) {
        fputs("Darky helper: out of memory\n", stderr);
        buffer_free(&request);
        return 1;
    }
    for (int index = first_arg; index < argc; index++) {
        if (buffer_append(&request, " ", 1) != 0 ||
            buffer_append_quoted(&request, argv[index]) != 0) {
            fputs("Darky helper: out of memory\n", stderr);
            buffer_free(&request);
            return 1;
        }
    }
    if (strcmp(command, "install-pack") == 0 && argc - first_arg == 1) {
        static const char progress_flag[] = " \"--progress\"";
        if (buffer_append(&request, progress_flag, sizeof(progress_flag) - 1) != 0) {
            fputs("Darky helper: out of memory\n", stderr);
            buffer_free(&request);
            return 1;
        }
    }
    if (request.len > UINT32_MAX) {
        fputs("Darky helper: request too large\n", stderr);
        buffer_free(&request);
        return 1;
    }
    uint32_t command_len = (uint32_t)request.len;
    if (buffer_reserve(&request, 8) != 0) {
        fputs("Darky helper: out of memory\n", stderr);
        buffer_free(&request);
        return 1;
    }
    /* Framed request: "DKY1" + big-endian command length + command bytes. */
    memmove(request.data + 8, request.data, command_len);
    memcpy(request.data, "DKY1", 4);
    request.data[4] = (char)((command_len >> 24) & 0xffu);
    request.data[5] = (char)((command_len >> 16) & 0xffu);
    request.data[6] = (char)((command_len >> 8) & 0xffu);
    request.data[7] = (char)(command_len & 0xffu);
    request.len = (size_t)command_len + 8;
    request.data[request.len] = '\0';

    const char *socket_path = getenv("DARKY_ANDROID_SOCKET");
    if (!socket_path || socket_path[0] == '\0') {
        socket_path = DEFAULT_SOCKET_PATH;
    }

    signal(SIGPIPE, SIG_IGN);
    int fd = connect_helper(socket_path);
    if (fd < 0) {
        fprintf(stderr, "Darky helper: cannot connect to %s: %s\n",
                socket_path, strerror(errno));
        buffer_free(&request);
        return 1;
    }
    if (write_all(fd, request.data, request.len) != 0) {
        fprintf(stderr, "Darky helper: cannot send request: %s\n",
                strerror(errno));
        close(fd);
        buffer_free(&request);
        return 1;
    }
    buffer_free(&request);

    struct buffer stdout_buf = {0};
    struct buffer stderr_buf = {0};
    int exit_code = 0;
    int response_result =
        read_streamed_response(fd, &exit_code, &stdout_buf, &stderr_buf);
    close(fd);
    if (response_result == 1) {
        fprintf(stderr, "Darky helper: cannot read response: %s\n",
                strerror(errno));
        buffer_free(&stdout_buf);
        buffer_free(&stderr_buf);
        return 1;
    }
    if (response_result != 0) {
        fputs("Darky helper: malformed or invalid response from app\n", stderr);
        buffer_free(&stdout_buf);
        buffer_free(&stderr_buf);
        return 1;
    }
    if (stdout_buf.len > 0 &&
        write_all(STDOUT_FILENO, stdout_buf.data, stdout_buf.len) != 0) {
        fprintf(stderr, "Darky helper: cannot write stdout: %s\n",
                strerror(errno));
        buffer_free(&stdout_buf);
        buffer_free(&stderr_buf);
        return 1;
    }
    if (stderr_buf.len > 0 &&
        write_all(STDERR_FILENO, stderr_buf.data, stderr_buf.len) != 0) {
        buffer_free(&stdout_buf);
        buffer_free(&stderr_buf);
        return 1;
    }
    buffer_free(&stdout_buf);
    buffer_free(&stderr_buf);
    return exit_code;
}
