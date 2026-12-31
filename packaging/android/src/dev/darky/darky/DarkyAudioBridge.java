package dev.darky.darky;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTimestamp;
import android.media.AudioTrack;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.RandomAccessFile;

/**
 * Streams raw PCM from the guest ALSA FIFO to Android AudioTrack.
 *
 * The guest side uses a Darky ALSA ioplug that writes fixed-format 48 kHz
 * stereo S16_LE samples into `/run/darky/audio.fifo` (host
 * `<files>/apps/audio.fifo`) without blocking on FIFO backpressure. A single
 * long-lived daemon thread waits for writers, creates an AudioTrack per
 * stream, and drains it when the writer closes the FIFO. The bridge also
 * publishes the number of frames still queued downstream in
 * `<files>/apps/audio-latency` so the guest plugin can include AudioTrack
 * latency in ALSA delay reports and keep A/V sync tight.
 */
final class DarkyAudioBridge {
    static final int SAMPLE_RATE = 48000;
    static final int CHANNELS = 2;
    static final int BYTES_PER_FRAME = CHANNELS * 2;
    static final int BYTES_PER_SECOND = SAMPLE_RATE * BYTES_PER_FRAME;
    static final int READ_BYTES = 4096; // ~21 ms of audio, bounds FIFO turnaround.
    static final int MIN_BUFFER_BYTES = BYTES_PER_SECOND / 10; // 100 ms
    static final int MAX_LATENCY_FRAMES = SAMPLE_RATE * 5;
    private static final String LATENCY_FILE = "audio-latency";
    private static final String TAG = "DarkyAudio";
    private static final Object LOCK = new Object();
    private static boolean started;

    interface Sink {
        int write(byte[] data, int offset, int length);
    }

    private DarkyAudioBridge() {}

    /** Path used by the host audio reader (and bind-mounted to the guest). */
    static File fifoPath(File filesDir) {
        return new File(new File(filesDir, "apps"), "audio.fifo");
    }

    /** Path where the host publishes downstream AudioTrack queue depth. */
    static File latencyPath(File filesDir) {
        return new File(new File(filesDir, "apps"), LATENCY_FILE);
    }

    /** Start the singleton FIFO reader thread, if not already running. */
    static void start(File filesDir) {
        if (filesDir == null) {
            return;
        }
        final File fifo = fifoPath(filesDir);
        final File latency = latencyPath(filesDir);
        synchronized (LOCK) {
            if (started) {
                return;
            }
            started = true;
        }
        Thread thread = new Thread(new Runnable() {
            @Override
            public void run() {
                audioLoop(fifo, latency);
            }
        }, "darky-audio");
        thread.setDaemon(true);
        thread.start();
    }

    private static void audioLoop(File fifo, File latency) {
        byte[] buffer = new byte[READ_BYTES];
        RandomAccessFile latencyFile = openLatencyFile(latency);
        while (true) {
            FileInputStream input = null;
            AudioTrack track = null;
            AudioTimestamp timestamp = new AudioTimestamp();
            long bytesWritten = 0;
            try {
                input = new FileInputStream(fifo);
                while (true) {
                    int count = input.read(buffer);
                    if (count <= 0) {
                        break;
                    }
                    if (track == null) {
                        track = createTrack();
                        if (track != null) {
                            try {
                                track.play();
                            } catch (IllegalStateException error) {
                                Log.w(TAG, "AudioTrack.play failed: " + error);
                                releaseQuietly(track);
                                track = null;
                            }
                        }
                    }
                    if (track != null) {
                        if (!writeFully(new TrackSink(track), buffer, count)) {
                            Log.w(TAG, "AudioTrack.write failed; reopening stream");
                            break;
                        }
                        bytesWritten += count;
                        reportLatency(latencyFile, track, timestamp,
                                bytesWritten / BYTES_PER_FRAME);
                    } else {
                        sleepPaced(count);
                    }
                }
                if (track != null) {
                    drainTrack(track, bytesWritten / BYTES_PER_FRAME, latencyFile,
                            timestamp);
                }
            } catch (IOException error) {
                // FIFO may not exist yet during startup or may be recreated.
                sleepQuietly(100);
            } finally {
                if (input != null) {
                    try {
                        input.close();
                    } catch (IOException ignored) {
                        // FIFO close failure is not actionable.
                    }
                }
                releaseQuietly(track);
                writeLatency(latencyFile, 0);
            }
            sleepQuietly(20);
        }
    }

    private static final class TrackSink implements Sink {
        private final AudioTrack track;

        TrackSink(AudioTrack track) {
            this.track = track;
        }

        @Override
        public int write(byte[] data, int offset, int length) {
            return track.write(data, offset, length);
        }
    }

    /** Write all bytes, tolerating partial blocking writes. */
    static boolean writeFully(Sink sink, byte[] data, int length) {
        int offset = 0;
        while (offset < length) {
            int written = sink.write(data, offset, length - offset);
            if (written <= 0) {
                return false;
            }
            offset += written;
        }
        return true;
    }

    /** Delay used to pace audio when AudioTrack is unavailable. */
    static int pacingDelayMs(int byteCount) {
        if (byteCount <= 0) {
            return 0;
        }
        long delay = ((long) byteCount * 1000L) / BYTES_PER_SECOND;
        if (delay < 1L) {
            return 1;
        }
        return (int) Math.min(delay, 250L);
    }

    /**
     * Estimate frames already presented to the output from an AudioTimestamp
     * snapshot, extrapolating to the current monotonic time.
     */
    static long estimatePlayedFrames(long framePosition, long timestampNanos,
            long nowNanos, int sampleRate) {
        long position = framePosition & 0xffffffffL;
        if (timestampNanos <= 0L || nowNanos <= timestampNanos || sampleRate <= 0) {
            return position;
        }
        long elapsed = nowNanos - timestampNanos;
        long extra = (elapsed / 1000L) * sampleRate / 1000000L;
        return position + extra;
    }

    /** Remaining queued frames, clamped to a bounded non-negative range. */
    static long latencyFrames(long framesWritten, long playedFrames) {
        long played = Math.max(0L, playedFrames);
        long remaining = framesWritten - played;
        if (remaining <= 0L) {
            return 0L;
        }
        if (remaining > MAX_LATENCY_FRAMES) {
            return MAX_LATENCY_FRAMES;
        }
        return remaining;
    }

    private static long playedFrames(AudioTrack track, AudioTimestamp timestamp,
            long nowNanos) {
        try {
            if (track.getTimestamp(timestamp)) {
                return estimatePlayedFrames(timestamp.framePosition,
                        timestamp.nanoTime, nowNanos, SAMPLE_RATE);
            }
        } catch (RuntimeException ignored) {
            // Fall back to the playback head below.
        }
        return track.getPlaybackHeadPosition() & 0xffffffffL;
    }

    private static void reportLatency(RandomAccessFile latencyFile, AudioTrack track,
            AudioTimestamp timestamp, long framesWritten) {
        if (latencyFile == null) {
            return;
        }
        long now = System.nanoTime();
        long played = playedFrames(track, timestamp, now);
        writeLatency(latencyFile, latencyFrames(framesWritten, played));
    }

    private static RandomAccessFile openLatencyFile(File path) {
        try {
            File parent = path.getParentFile();
            if (parent != null && !parent.exists() && !parent.mkdirs() && !parent.exists()) {
                return null;
            }
            RandomAccessFile file = new RandomAccessFile(path, "rw");
            if (file.length() < 8L) {
                file.writeLong(0L);
            }
            return file;
        } catch (IOException error) {
            Log.w(TAG, "latency reporter unavailable: " + error);
            return null;
        }
    }

    /** Publish downstream queue depth as an atomic big-endian 64-bit count. */
    static void writeLatency(RandomAccessFile file, long frames) {
        if (file == null) {
            return;
        }
        long clamped = Math.max(0L, Math.min(frames, MAX_LATENCY_FRAMES));
        try {
            file.seek(0L);
            file.writeLong(clamped);
        } catch (IOException ignored) {
            // Latency feedback is best-effort; audio playback must continue.
        }
    }

    private static void sleepPaced(int byteCount) {
        sleepQuietly(pacingDelayMs(byteCount));
    }

    private static void sleepQuietly(long millis) {
        if (millis <= 0) {
            return;
        }
        try {
            Thread.sleep(millis);
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
    }

    private static AudioTrack createTrack() {
        try {
            int minBuffer = AudioTrack.getMinBufferSize(
                    SAMPLE_RATE,
                    AudioFormat.CHANNEL_OUT_STEREO,
                    AudioFormat.ENCODING_PCM_16BIT);
            if (minBuffer <= 0) {
                minBuffer = MIN_BUFFER_BYTES;
            }
            int bufferSize = Math.max(minBuffer, MIN_BUFFER_BYTES);
            AudioAttributes attributes = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build();
            AudioFormat format = new AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build();
            AudioTrack track = buildTrack(attributes, format, bufferSize,
                    AudioTrack.PERFORMANCE_MODE_LOW_LATENCY);
            if (track == null) {
                track = buildTrack(attributes, format, bufferSize,
                        AudioTrack.PERFORMANCE_MODE_NONE);
            }
            if (track == null) {
                return null;
            }
            if (track.getState() != AudioTrack.STATE_INITIALIZED) {
                Log.w(TAG, "AudioTrack did not initialize (state=" + track.getState() + ")");
                releaseQuietly(track);
                return null;
            }
            Log.i(TAG, "AudioTrack ready: " + SAMPLE_RATE + " Hz stereo, min="
                    + minBuffer + " buffer=" + bufferSize + " capacity="
                    + track.getBufferCapacityInFrames() + " mode="
                    + track.getPerformanceMode());
            return track;
        } catch (RuntimeException error) {
            Log.w(TAG, "AudioTrack unavailable: " + error);
            return null;
        }
    }

    private static AudioTrack buildTrack(AudioAttributes attributes, AudioFormat format,
            int bufferSize, int performanceMode) {
        try {
            AudioTrack track = new AudioTrack.Builder()
                    .setAudioAttributes(attributes)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(bufferSize)
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .setPerformanceMode(performanceMode)
                    .build();
            if (track.getState() == AudioTrack.STATE_INITIALIZED) {
                return track;
            }
            releaseQuietly(track);
        } catch (RuntimeException error) {
            Log.w(TAG, "AudioTrack build failed (mode=" + performanceMode + "): " + error);
        }
        return null;
    }

    /** Wait briefly for queued PCM to finish playing before release. */
    private static void drainTrack(AudioTrack track, long framesWritten,
            RandomAccessFile latencyFile, AudioTimestamp timestamp) {
        long deadline = System.currentTimeMillis() + 2000L;
        while (framesWritten > 0L && System.currentTimeMillis() < deadline) {
            if (track.getPlayState() != AudioTrack.PLAYSTATE_PLAYING) {
                break;
            }
            reportLatency(latencyFile, track, timestamp, framesWritten);
            long head = track.getPlaybackHeadPosition() & 0xffffffffL;
            if (head >= framesWritten) {
                break;
            }
            sleepQuietly(20);
        }
        writeLatency(latencyFile, 0);
    }

    private static void releaseQuietly(AudioTrack track) {
        if (track == null) {
            return;
        }
        try {
            track.stop();
        } catch (RuntimeException ignored) {
            // Track may already be stopped or uninitialized.
        }
        try {
            track.release();
        } catch (RuntimeException ignored) {
            // Already released.
        }
    }
}
