package com.ikerstudio.musicplayer;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;

/** Letra incrustada en el archivo: ID3v2 (USLT) en MP3 y comentarios Vorbis en FLAC. */
final class TagLyrics {

    private static final int MAX = 4 * 1024 * 1024;

    static String read(InputStream stream) throws IOException {
        DataInputStream in = new DataInputStream(stream);
        byte[] magic = new byte[4];
        in.readFully(magic);
        String head = new String(magic, StandardCharsets.ISO_8859_1);
        if (head.startsWith("ID3")) return id3(in, magic[3]);
        if (head.equals("fLaC")) return flac(in);
        return null;
    }

    private static String id3(DataInputStream in, int version) throws IOException {
        if (version != 3 && version != 4) return null;
        in.readByte();
        int flags = in.readUnsignedByte();
        long remaining = syncsafe(in.readInt());
        if ((flags & 0x40) != 0) {
            int size = in.readInt();
            int extra = version == 4 ? syncsafe(size) - 4 : size;
            skip(in, extra);
            remaining -= extra + 4;
        }
        while (remaining > 10) {
            byte[] id = new byte[4];
            in.readFully(id);
            int raw = in.readInt();
            in.readShort();
            int size = version == 4 ? syncsafe(raw) : raw;
            remaining -= 10 + size;
            if (id[0] == 0 || size <= 0 || remaining < 0) break;
            if (new String(id, StandardCharsets.ISO_8859_1).equals("USLT") && size < MAX && size > 5) {
                byte[] data = new byte[size];
                in.readFully(data);
                int encoding = data[0];
                Charset charset = encoding == 1 ? StandardCharsets.UTF_16
                    : encoding == 2 ? StandardCharsets.UTF_16BE
                    : encoding == 3 ? StandardCharsets.UTF_8 : StandardCharsets.ISO_8859_1;
                int step = encoding == 1 || encoding == 2 ? 2 : 1;
                int i = 4;
                // Saltar la descripción (terminada en cero).
                while (i + step <= data.length && !(data[i] == 0 && (step == 1 || data[i + 1] == 0))) i += step;
                i += step;
                if (i >= data.length) return null;
                return new String(data, i, data.length - i, charset).replace("\u0000", "").trim();
            }
            skip(in, size);
        }
        return null;
    }

    private static String flac(DataInputStream in) throws IOException {
        boolean last = false;
        while (!last) {
            int header = in.readInt();
            last = (header & 0x80000000) != 0;
            int type = (header >> 24) & 0x7f;
            int size = header & 0xffffff;
            if (type == 4 && size < MAX) {
                skip(in, Integer.reverseBytes(in.readInt()));
                int count = Integer.reverseBytes(in.readInt());
                for (int i = 0; i < count; i++) {
                    int length = Integer.reverseBytes(in.readInt());
                    if (length < 0 || length > MAX) return null;
                    byte[] data = new byte[length];
                    in.readFully(data);
                    String comment = new String(data, StandardCharsets.UTF_8);
                    int eq = comment.indexOf('=');
                    if (eq > 0 && comment.substring(0, eq).toUpperCase().endsWith("LYRICS")) return comment.substring(eq + 1);
                }
                return null;
            }
            skip(in, size);
        }
        return null;
    }

    private static int syncsafe(int v) {
        return ((v & 0x7f000000) >> 3) | ((v & 0x7f0000) >> 2) | ((v & 0x7f00) >> 1) | (v & 0x7f);
    }

    private static void skip(DataInputStream in, long n) throws IOException {
        while (n > 0) {
            long done = in.skip(n);
            if (done <= 0) {
                in.readByte();
                done = 1;
            }
            n -= done;
        }
    }
}
