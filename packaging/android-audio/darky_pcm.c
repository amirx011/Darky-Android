/* Darky Android ALSA output plugin.
 *
 * Minimal freestanding ABI declarations: built with clang targeting the
 * guest glibc ABI without needing libc/ALSA development headers. Guest audio
 * is streamed to the host AudioTrack bridge through a non-blocking FIFO so
 * clients never stall on Android playback backpressure, while timerfd-backed
 * polling keeps ALSA's playback clock and delay reporting real-time paced.
 */
typedef unsigned long size_t;
typedef unsigned long snd_pcm_uframes_t;
typedef long snd_pcm_sframes_t;
typedef int snd_pcm_stream_t;
typedef int snd_pcm_state_t;
typedef int snd_pcm_access_t;
typedef int snd_pcm_format_t;

typedef struct snd_pcm snd_pcm_t;
typedef struct snd_pcm_hw_params snd_pcm_hw_params_t;
typedef struct snd_pcm_sw_params snd_pcm_sw_params_t;
typedef struct snd_output snd_output_t;
typedef struct snd_pcm_chmap_query snd_pcm_chmap_query_t;
typedef struct snd_pcm_chmap snd_pcm_chmap_t;
struct pollfd;

typedef struct snd_pcm_channel_area {
    void *addr;
    unsigned int first;
    unsigned int step;
} snd_pcm_channel_area_t;

typedef struct snd_pcm_ioplug snd_pcm_ioplug_t;
typedef struct snd_pcm_ioplug_callback snd_pcm_ioplug_callback_t;

struct snd_pcm_ioplug {
    unsigned int version;
    const char *name;
    unsigned int flags;
    int poll_fd;
    unsigned int poll_events;
    unsigned int mmap_rw;
    const snd_pcm_ioplug_callback_t *callback;
    void *private_data;
    snd_pcm_t *pcm;
    snd_pcm_stream_t stream;
    snd_pcm_state_t state;
    volatile snd_pcm_uframes_t appl_ptr;
    volatile snd_pcm_uframes_t hw_ptr;
    int nonblock;
    snd_pcm_access_t access;
    snd_pcm_format_t format;
    unsigned int channels;
    unsigned int rate;
    snd_pcm_uframes_t period_size;
    snd_pcm_uframes_t buffer_size;
};

struct snd_pcm_ioplug_callback {
    int (*start)(snd_pcm_ioplug_t *io);
    int (*stop)(snd_pcm_ioplug_t *io);
    snd_pcm_sframes_t (*pointer)(snd_pcm_ioplug_t *io);
    snd_pcm_sframes_t (*transfer)(snd_pcm_ioplug_t *io,
                                  const snd_pcm_channel_area_t *areas,
                                  snd_pcm_uframes_t offset,
                                  snd_pcm_uframes_t size);
    int (*close)(snd_pcm_ioplug_t *io);
    int (*hw_params)(snd_pcm_ioplug_t *io, snd_pcm_hw_params_t *params);
    int (*hw_free)(snd_pcm_ioplug_t *io);
    int (*sw_params)(snd_pcm_ioplug_t *io, snd_pcm_sw_params_t *params);
    int (*prepare)(snd_pcm_ioplug_t *io);
    int (*drain)(snd_pcm_ioplug_t *io);
    int (*pause)(snd_pcm_ioplug_t *io, int enable);
    int (*resume)(snd_pcm_ioplug_t *io);
    int (*poll_descriptors_count)(snd_pcm_ioplug_t *io);
    int (*poll_descriptors)(snd_pcm_ioplug_t *io, struct pollfd *pfd,
                            unsigned int space);
    int (*poll_revents)(snd_pcm_ioplug_t *io, struct pollfd *pfd,
                        unsigned int nfds, unsigned short *revents);
    void (*dump)(snd_pcm_ioplug_t *io, snd_output_t *out);
    int (*delay)(snd_pcm_ioplug_t *io, snd_pcm_sframes_t *delayp);
    snd_pcm_chmap_query_t **(*query_chmaps)(snd_pcm_ioplug_t *io);
    snd_pcm_chmap_t *(*get_chmap)(snd_pcm_ioplug_t *io);
    int (*set_chmap)(snd_pcm_ioplug_t *io, const snd_pcm_chmap_t *map);
};

struct pollfd {
    int fd;
    short events;
    short revents;
};

struct timespec {
    long tv_sec;
    long tv_nsec;
};

struct itimerspec {
    struct timespec it_interval;
    struct timespec it_value;
};

extern int snd_pcm_ioplug_create(snd_pcm_ioplug_t *io, const char *name,
                                 snd_pcm_stream_t stream, int mode);
extern int snd_pcm_ioplug_set_param_minmax(snd_pcm_ioplug_t *io, int type,
                                           unsigned int min,
                                           unsigned int max);
extern int snd_pcm_ioplug_set_param_list(snd_pcm_ioplug_t *io, int type,
                                         unsigned int num_list,
                                         const unsigned int *list);
extern void *malloc(size_t size);
extern void free(void *ptr);
extern void *memset(void *dst, int c, size_t n);
extern void *memcpy(void *dst, const void *src, size_t n);
extern void *memmove(void *dst, const void *src, size_t n);
extern int clock_gettime(int clk_id, struct timespec *tp);
extern int open(const char *path, int flags, ...);
extern long read(int fd, void *buf, size_t count);
extern long write(int fd, const void *buf, size_t count);
extern long pread(int fd, void *buf, size_t count, long offset);
extern int close(int fd);
extern int timerfd_create(int clockid, int flags);
extern int timerfd_settime(int fd, int flags,
                           const struct itimerspec *new_value,
                           struct itimerspec *old_value);

#define SND_PCM_STREAM_PLAYBACK 0
#define SND_PCM_ACCESS_MMAP_INTERLEAVED 0
#define SND_PCM_ACCESS_RW_INTERLEAVED 3
#define SND_PCM_FORMAT_S16_LE 2
#define SND_PCM_IOPLUG_VERSION 0x010002U
#define SND_PCM_IOPLUG_FLAG_BOUNDARY_WA (1U << 2)

#define SND_PCM_IOPLUG_HW_ACCESS 0
#define SND_PCM_IOPLUG_HW_FORMAT 1
#define SND_PCM_IOPLUG_HW_CHANNELS 2
#define SND_PCM_IOPLUG_HW_RATE 3
#define SND_PCM_IOPLUG_HW_PERIOD_BYTES 4
#define SND_PCM_IOPLUG_HW_BUFFER_BYTES 5
#define SND_PCM_IOPLUG_HW_PERIODS 6

#define CLOCK_MONOTONIC 1
#define O_RDONLY 0
#define O_RDWR 2
#define O_NONBLOCK 0x800
#define O_CLOEXEC 0x80000
#define TFD_CLOEXEC O_CLOEXEC
#define TFD_NONBLOCK O_NONBLOCK
#define POLLIN 0x0001
#define POLLOUT 0x0004

#define DARKY_FIFO_PATH "/run/darky/audio.fifo"
#define DARKY_LATENCY_PATH "/run/darky/audio-latency"
#define FRAME_BYTES 4U
#define DARKY_MAX_PIPELINE_LATENCY_SECONDS 5U

typedef struct darky_pcm {
    snd_pcm_ioplug_t io;
    snd_pcm_uframes_t period_size;
    snd_pcm_uframes_t buffer_size;
    unsigned int rate;
    int fifo_fd;
    int timer_fd;
    int running;
    unsigned long long anchor_ns;
    snd_pcm_uframes_t hw_anchor_total;
    snd_pcm_uframes_t hw_total;
    snd_pcm_uframes_t appl_total;
    unsigned char *pending;
    unsigned int pending_cap;
    unsigned int pending_off;
    unsigned int pending_len;
    snd_pcm_uframes_t pending_first_frame;
} darky_pcm_t;

static unsigned long long now_ns(void)
{
    struct timespec ts;
    ts.tv_sec = 0;
    ts.tv_nsec = 0;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (unsigned long long)ts.tv_sec * 1000000000ULL +
           (unsigned long long)ts.tv_nsec;
}

static void arm_timer(darky_pcm_t *s)
{
    struct itimerspec its;
    unsigned long long ns;
    if (s->timer_fd < 0 || s->rate == 0 || s->period_size == 0)
        return;
    ns = (unsigned long long)s->period_size * 1000000000ULL / s->rate;
    if (ns < 2000000ULL)
        ns = 2000000ULL;
    if (ns > 50000000ULL)
        ns = 50000000ULL;
    its.it_value.tv_sec = (long)(ns / 1000000000ULL);
    its.it_value.tv_nsec = (long)(ns % 1000000000ULL);
    its.it_interval = its.it_value;
    timerfd_settime(s->timer_fd, 0, &its, 0);
}

static void disarm_timer(darky_pcm_t *s)
{
    struct itimerspec its;
    if (s->timer_fd < 0)
        return;
    its.it_value.tv_sec = 0;
    its.it_value.tv_nsec = 0;
    its.it_interval.tv_sec = 0;
    its.it_interval.tv_nsec = 0;
    timerfd_settime(s->timer_fd, 0, &its, 0);
}

static int open_fifo(darky_pcm_t *s)
{
    if (s->fifo_fd >= 0)
        return s->fifo_fd;
    s->fifo_fd = open(DARKY_FIFO_PATH, O_RDWR | O_NONBLOCK | O_CLOEXEC, 0);
    return s->fifo_fd;
}

static void close_fifo(darky_pcm_t *s)
{
    if (s->fifo_fd >= 0) {
        close(s->fifo_fd);
        s->fifo_fd = -1;
    }
}

static void update_clock(darky_pcm_t *s)
{
    unsigned long long now, elapsed, sec, rem, frames;
    snd_pcm_uframes_t target;
    if (!s->running)
        return;
    now = now_ns();
    if (s->anchor_ns == 0 || now <= s->anchor_ns) {
        s->anchor_ns = now;
        return;
    }
    elapsed = now - s->anchor_ns;
    sec = elapsed / 1000000000ULL;
    rem = elapsed % 1000000000ULL;
    frames = sec * (unsigned long long)s->rate +
             (rem * (unsigned long long)s->rate) / 1000000000ULL;
    target = s->hw_anchor_total + (snd_pcm_uframes_t)frames;
    if (target >= s->appl_total) {
        s->hw_total = s->appl_total;
        s->anchor_ns = now;
        s->hw_anchor_total = s->appl_total;
    } else {
        s->hw_total = target;
    }
}

static void compact_pending(darky_pcm_t *s)
{
    if (s->pending_off > 0 && s->pending_len > 0) {
        memmove(s->pending, s->pending + s->pending_off, s->pending_len);
        s->pending_off = 0;
    } else if (s->pending_len == 0) {
        s->pending_off = 0;
    }
}

static void drop_expired(darky_pcm_t *s)
{
    snd_pcm_uframes_t queued_frames;
    snd_pcm_uframes_t drop;
    if (s->pending_len < FRAME_BYTES)
        return;
    if (s->hw_total <= s->pending_first_frame)
        return;
    drop = s->hw_total - s->pending_first_frame;
    queued_frames = s->pending_len / FRAME_BYTES;
    if (drop > queued_frames)
        drop = queued_frames;
    if (drop == 0)
        return;
    s->pending_first_frame += drop;
    s->pending_off += (unsigned int)(drop * FRAME_BYTES);
    s->pending_len -= (unsigned int)(drop * FRAME_BYTES);
    if (s->pending_len == 0)
        s->pending_off = 0;
    else if (s->pending_off > s->pending_cap / 2)
        compact_pending(s);
}

static void flush_pending(darky_pcm_t *s)
{
    if (!s->running || s->fifo_fd < 0)
        return;
    while (s->pending_len > 0) {
        unsigned int chunk = s->pending_len;
        long n;
        if (chunk > 4096)
            chunk = 4096;
        n = write(s->fifo_fd, s->pending + s->pending_off, chunk);
        if (n <= 0)
            break;
        if ((n % (long)FRAME_BYTES) != 0) {
            /* Non-frame-aligned partial FIFO write: keep byte-level state
             * by rounding down; remaining bytes are discarded. */
            n -= n % (long)FRAME_BYTES;
        }
        if ((unsigned int)n > s->pending_len)
            n = (long)s->pending_len;
        s->pending_off += (unsigned int)n;
        s->pending_len -= (unsigned int)n;
        s->pending_first_frame += (snd_pcm_uframes_t)(n / (long)FRAME_BYTES);
    }
    if (s->pending_len == 0)
        s->pending_off = 0;
    else if (s->pending_off > s->pending_cap / 2)
        compact_pending(s);
}

static void reset_stream_state(darky_pcm_t *s)
{
    s->running = 0;
    s->anchor_ns = 0;
    s->hw_anchor_total = 0;
    s->hw_total = 0;
    s->appl_total = 0;
    s->pending_off = 0;
    s->pending_len = 0;
    s->pending_first_frame = 0;
    disarm_timer(s);
}

static int darky_start(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    open_fifo(s);
    s->running = 1;
    s->anchor_ns = now_ns();
    s->hw_anchor_total = s->hw_total;
    arm_timer(s);
    flush_pending(s);
    return 0;
}

static int darky_stop(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    update_clock(s);
    s->running = 0;
    disarm_timer(s);
    close_fifo(s);
    s->pending_off = 0;
    s->pending_len = 0;
    s->pending_first_frame = s->appl_total;
    return 0;
}

static snd_pcm_sframes_t darky_pointer(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    update_clock(s);
    drop_expired(s);
    flush_pending(s);
    return (snd_pcm_sframes_t)s->hw_total;
}

static snd_pcm_sframes_t darky_transfer(snd_pcm_ioplug_t *io,
                                        const snd_pcm_channel_area_t *areas,
                                        snd_pcm_uframes_t offset,
                                        snd_pcm_uframes_t size)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    unsigned int add_bytes;
    unsigned int start_byte;
    unsigned int needed;
    const unsigned char *src;

    if (size == 0)
        return 0;
    if (!s->pending ||
        (io->access != SND_PCM_ACCESS_RW_INTERLEAVED &&
         io->access != SND_PCM_ACCESS_MMAP_INTERLEAVED) ||
        io->format != SND_PCM_FORMAT_S16_LE || io->channels != 2U)
        return -22;
    update_clock(s);
    drop_expired(s);
    flush_pending(s);
    /* Start the playback clock when the first data arrives. */
    if (s->hw_total == s->appl_total) {
        s->anchor_ns = now_ns();
        s->hw_anchor_total = s->hw_total;
    }
    add_bytes = (unsigned int)size * FRAME_BYTES;
    if (add_bytes > s->pending_cap)
        return -12;
    if (s->pending_off + s->pending_len + add_bytes > s->pending_cap)
        compact_pending(s);
    if (s->pending_off + s->pending_len + add_bytes > s->pending_cap)
        return -12;
    start_byte = (unsigned int)(((unsigned long long)areas[0].first +
                  (unsigned long long)offset * areas[0].step) >> 3);
    src = (const unsigned char *)areas[0].addr + start_byte;
    needed = add_bytes;
    memcpy(s->pending + s->pending_off + s->pending_len, src, needed);
    s->pending_len += needed;
    s->appl_total += size;
    flush_pending(s);
    return (snd_pcm_sframes_t)size;
}

static int darky_close(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    if (!s)
        return 0;
    disarm_timer(s);
    close_fifo(s);
    if (s->timer_fd >= 0)
        close(s->timer_fd);
    if (s->pending)
        free(s->pending);
    free(s);
    return 0;
}

static int darky_hw_params(snd_pcm_ioplug_t *io, snd_pcm_hw_params_t *params)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    (void)params;
    if (s->pending) {
        free(s->pending);
        s->pending = 0;
    }
    s->period_size = io->period_size;
    s->buffer_size = io->buffer_size;
    s->rate = io->rate;
    if (s->buffer_size == 0 || s->rate == 0)
        return -22;
    s->pending_cap = (unsigned int)s->buffer_size * FRAME_BYTES;
    s->pending = (unsigned char *)malloc(s->pending_cap);
    if (!s->pending)
        return -12;
    reset_stream_state(s);
    return 0;
}

static int darky_hw_free(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    close_fifo(s);
    disarm_timer(s);
    if (s->pending) {
        free(s->pending);
        s->pending = 0;
    }
    s->pending_cap = 0;
    return 0;
}

static int darky_prepare(snd_pcm_ioplug_t *io)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    /* Drop any stale stream (e.g. after seek/drop) before starting anew. */
    close_fifo(s);
    reset_stream_state(s);
    return 0;
}

static int darky_pause(snd_pcm_ioplug_t *io, int enable)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    if (enable) {
        update_clock(s);
        s->running = 0;
        disarm_timer(s);
    } else {
        s->running = 1;
        s->anchor_ns = now_ns();
        s->hw_anchor_total = s->hw_total;
        arm_timer(s);
        flush_pending(s);
    }
    return 0;
}

static int darky_poll_revents(snd_pcm_ioplug_t *io, struct pollfd *pfd,
                              unsigned int nfds, unsigned short *revents)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    unsigned long long expirations;
    snd_pcm_uframes_t used;
    unsigned long long avail;
    if (nfds > 0 && s->timer_fd >= 0 && (pfd[0].revents & POLLIN)) {
        read(s->timer_fd, &expirations, sizeof(expirations));
    }
    update_clock(s);
    drop_expired(s);
    flush_pending(s);
    used = s->appl_total - s->hw_total;
    avail = (s->buffer_size > used) ? (unsigned long long)(s->buffer_size - used) : 0ULL;
    *revents = (unsigned short)(avail > 0 ? POLLOUT : 0);
    return 0;
}

/* Host AudioTrack bridge reports the frames still queued downstream in
 * /run/darky/audio-latency as a big-endian 64-bit count. Include that in
 * ALSA delay so A/V sync sees the complete guest-to-speaker pipeline. */
static snd_pcm_uframes_t downstream_latency_frames(darky_pcm_t *s)
{
    unsigned char buf[8];
    unsigned long long frames = 0;
    int fd;
    long n;
    unsigned int i;

    fd = open(DARKY_LATENCY_PATH, O_RDONLY | O_CLOEXEC, 0);
    if (fd < 0)
        return 0;
    n = pread(fd, buf, sizeof(buf), 0);
    close(fd);
    if (n != (long)sizeof(buf))
        return 0;
    for (i = 0; i < 8; i++)
        frames = (frames << 8) | (unsigned long long)buf[i];
    if (frames > (unsigned long long)s->rate *
                     (unsigned long long)DARKY_MAX_PIPELINE_LATENCY_SECONDS)
        return 0;
    return (snd_pcm_uframes_t)frames;
}

static int darky_delay(snd_pcm_ioplug_t *io, snd_pcm_sframes_t *delayp)
{
    darky_pcm_t *s = (darky_pcm_t *)io->private_data;
    snd_pcm_sframes_t delay_frames;
    update_clock(s);
    drop_expired(s);
    flush_pending(s);
    delay_frames = (snd_pcm_sframes_t)(s->appl_total - s->hw_total) +
                   (snd_pcm_sframes_t)downstream_latency_frames(s);
    if (delay_frames < 0)
        delay_frames = 0;
    *delayp = delay_frames;
    return 0;
}

/* Marker required by ALSA's snd_dlsym_verify() for PCM plugins. */
const char __snd_pcm_darky_open_dlsym_pcm_001 = 0;

static const snd_pcm_ioplug_callback_t darky_callbacks = {
    .start = darky_start,
    .stop = darky_stop,
    .pointer = darky_pointer,
    .transfer = darky_transfer,
    .close = darky_close,
    .hw_params = darky_hw_params,
    .hw_free = darky_hw_free,
    .prepare = darky_prepare,
    .pause = darky_pause,
    .poll_revents = darky_poll_revents,
    .delay = darky_delay,
};

int _snd_pcm_darky_open(snd_pcm_t **pcmp, const char *name, void *root,
                        void *conf, snd_pcm_stream_t stream, int mode)
{
    darky_pcm_t *s;
    unsigned int list;
    int err;
    (void)root;
    (void)conf;
    if (stream != SND_PCM_STREAM_PLAYBACK)
        return -22;
    s = (darky_pcm_t *)malloc(sizeof(*s));
    if (!s)
        return -12;
    memset(s, 0, sizeof(*s));
    s->fifo_fd = -1;
    s->timer_fd = timerfd_create(CLOCK_MONOTONIC,
                                 TFD_NONBLOCK | TFD_CLOEXEC);
    s->io.version = SND_PCM_IOPLUG_VERSION;
    s->io.name = "darky";
    s->io.flags = SND_PCM_IOPLUG_FLAG_BOUNDARY_WA;
    s->io.poll_fd = s->timer_fd;
    s->io.poll_events = POLLIN;
    s->io.mmap_rw = 1;
    s->io.callback = &darky_callbacks;
    s->io.private_data = s;
    err = snd_pcm_ioplug_create(&s->io, name, stream, mode);
    if (err < 0) {
        if (s->timer_fd >= 0)
            close(s->timer_fd);
        free(s);
        return err;
    }
    list = SND_PCM_ACCESS_MMAP_INTERLEAVED;
    snd_pcm_ioplug_set_param_list(&s->io, SND_PCM_IOPLUG_HW_ACCESS, 1, &list);
    list = SND_PCM_FORMAT_S16_LE;
    snd_pcm_ioplug_set_param_list(&s->io, SND_PCM_IOPLUG_HW_FORMAT, 1, &list);
    list = 2;
    snd_pcm_ioplug_set_param_list(&s->io, SND_PCM_IOPLUG_HW_CHANNELS, 1, &list);
    list = 48000;
    snd_pcm_ioplug_set_param_list(&s->io, SND_PCM_IOPLUG_HW_RATE, 1, &list);
    snd_pcm_ioplug_set_param_minmax(&s->io, SND_PCM_IOPLUG_HW_PERIOD_BYTES,
                                    1024, 8192);
    snd_pcm_ioplug_set_param_minmax(&s->io, SND_PCM_IOPLUG_HW_BUFFER_BYTES,
                                    4096, 19200);
    snd_pcm_ioplug_set_param_minmax(&s->io, SND_PCM_IOPLUG_HW_PERIODS, 2, 16);
    *pcmp = s->io.pcm;
    return 0;
}
