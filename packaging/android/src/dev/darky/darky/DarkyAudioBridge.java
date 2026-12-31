package dev.darky.darky;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTrack;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;

/**
 * Streams raw PCM from the guest ALSA FIFO to Android AudioTrack.
 *
 * The guest side writes fixed-format 48 kHz stereo S16_LE samples into
 * `/run/darky/audio.fifo` (host `<files>/apps/audio.fifo`). A single
 * long-lived daemon thread waits for writers, creates an AudioTrack per
 * stream, and drains it when the writer closes the FIFO. Keeping the reader
 * open also paces ALSA clients because FIFO/backpressure tracks real
 * playback speed instead of letting a null ALSA slave run free.
 */
final class DarkyAudioBridge {
    static final int SAMPLE_RATE = 48000;
    static final int CHANNELS = 2;
    static final int BYTES_PER_FRAME = CHANNELS * 2;
    static final int BYTES_PER_SECOND = SAMPLE_RATE * BYTES_PER_FRAME;
    private static final int READ_BYTES = 16384;
    private static final int MIN_BUFFER_BYTES = BYTES_PER_SECOND / 5; // 200 ms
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

    /** Start the singleton FIFO reader thread, if not already running. */
    static void start(File filesDir) {
        if (filesDir == null) {
            return;
        }
        final File fifo = fifoPath(filesDir);
        synchronized (LOCK) {
            if (started) {
                return;
            }
            started = true;
        }
        Thread thread = new Thread(new Runnable() {
            @Override
            public void run() {
                audioLoop(fifo);
            }
        }, "darky-audio");
        thread.setDaemon(true);
        thread.start();
    }

    private static void audioLoop(File fifo) {
        byte[] buffer = new byte[READ_BYTES];
        while (true) {
            FileInputStream input = null;
            AudioTrack track = null;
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
                    } else {
                        sleepPaced(count);
                    }
                }
                if (track != null) {
                    drainTrack(track, bytesWritten / BYTES_PER_FRAME);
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
                minBuffer = BYTES_PER_SECOND / 10;
            }
            int bufferSize = Math.max(minBuffer * 2, MIN_BUFFER_BYTES);
            AudioAttributes attributes = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build();
            AudioFormat format = new AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build();
            AudioTrack track = new AudioTrack.Builder()
                    .setAudioAttributes(attributes)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(bufferSize)
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .build();
            if (track.getState() != AudioTrack.STATE_INITIALIZED) {
                Log.w(TAG, "AudioTrack did not initialize (state=" + track.getState() + ")");
                releaseQuietly(track);
                return null;
            }
            Log.i(TAG, "AudioTrack ready: " + SAMPLE_RATE + " Hz stereo, buffer=" + bufferSize);
            return track;
        } catch (RuntimeException error) {
            Log.w(TAG, "AudioTrack unavailable: " + error);
            return null;
        }
    }

    /** Wait briefly for queued PCM to finish playing before release. */
    private static void drainTrack(AudioTrack track, long framesWritten) {
        long deadline = System.currentTimeMillis() + 2000L;
        while (framesWritten > 0L && System.currentTimeMillis() < deadline) {
            if (track.getPlayState() != AudioTrack.PLAYSTATE_PLAYING) {
                break;
            }
            long head = track.getPlaybackHeadPosition() & 0xffffffffL;
            if (head >= framesWritten) {
                break;
            }
            sleepQuietly(20);
        }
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
