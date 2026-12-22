#include "source/dlcore.h"
#include "source/playlist.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void)
{
    DlTrack t[DL_MAX_RESULTS];
    int n = dl_parse_search("{\"results\":[{\"id\":\"4PTG3Z6ehGkBFwjybzWkR8\",\"title\":\"Uno\",\"artist\":\"Ana\",\"album\":\"D\",\"duration_ms\":213500},"
                            "{\"id\":\"mala\",\"title\":\"x\"},{\"id\":\"4PTG3Z6ehGkBFwjybzWkR8\",\"title\":\"\"},{\"id\":\"1111111111111111111111\",\"title\":\"Dos\"}]}", t, DL_MAX_RESULTS);
    assert(n == 2 && !strcmp(t[0].title, "Uno") && t[0].seconds == 213 && !strcmp(t[0].url, "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8"));
    assert(!strcmp(t[1].artist, "") && t[1].seconds == 0);
    assert(dl_parse_search("no es json", t, 5) == 0 && dl_parse_search(NULL, t, 5) == 0 && dl_parse_search("{\"results\":[{\"id\":\"4PTG3Z6ehGkBFwjybzWkR8\",\"title\":\"A\"}]}", t, 0) == 0);

    DlJob j;
    const char *job = "{\"id\":\"0123456789abcdef\",\"status\":\"COMPLETED\",\"progress\":100,\"name\":\"Mi lista\",\"total\":2,\"processed\":2,\"error\":null,"
                      "\"files\":[{\"index\":0,\"name\":\"a.mp3\",\"rel\":\"Art/2020 - D/01 - a.mp3\",\"size\":1234},{\"index\":1,\"name\":\"..\",\"rel\":\"../x.mp3\",\"size\":1}]}";
    assert(dl_parse_job(job, &j) && j.status == DLJ_COMPLETED && j.fileCount == 2 && j.total == 2 && !strcmp(j.name, "Mi lista") && !strcmp(j.error, ""));
    char name[200];
    long bytes = 0;
    assert(dl_job_file(job, 0, name, sizeof(name), &bytes) && !strcmp(name, "Art/2020 - D/01 - a.mp3") && bytes == 1234);
    assert(!dl_job_file(job, 1, name, sizeof(name), &bytes) && !dl_job_file(job, 5, name, sizeof(name), &bytes));
    assert(!dl_parse_job("{\"id\":\"zz\",\"status\":\"QUEUED\"}", &j) && !dl_parse_job("{\"id\":\"0123456789abcdef\",\"status\":\"RARO\"}", &j) && !dl_parse_job("x", &j));
    assert(dl_parse_job("{\"id\":\"0123456789abcdef\",\"status\":\"FAILED\",\"error\":\"YouTube pide iniciar sesión\"}", &j) && j.status == DLJ_FAILED && strstr(j.error, "YouTube"));

    char out[300];
    assert(dl_base_url("  https://mi-sitio.netlify.app/  ", out, sizeof(out)) && !strcmp(out, "https://mi-sitio.netlify.app"));
    assert(!dl_base_url("http://x.netlify.app", out, sizeof(out)) && !dl_base_url("https://", out, sizeof(out)) && !dl_base_url("https://a b.com", out, sizeof(out)) && !dl_base_url("", out, sizeof(out)));

    dl_safe_name("AC/DC: Back In Black?.mp3", out, sizeof(out));
    assert(!strcmp(out, "AC_DC_ Back In Black_.mp3"));
    dl_safe_name("...", out, sizeof(out));
    assert(!strcmp(out, "Descarga"));
    assert(dl_safe_rel("a\\b/c.mp3", out, sizeof(out)) && !strcmp(out, "a/b/c.mp3"));
    assert(!dl_safe_rel("../a", out, sizeof(out)) && !dl_safe_rel("/etc/x", out, sizeof(out)) && !dl_safe_rel("C:/x", out, sizeof(out)) && !dl_safe_rel("a/./b", out, sizeof(out)) && !dl_safe_rel("", out, sizeof(out)));

    assert(dl_is_offline(503, "{\"status\":\"offline\",\"error\":\"x\"}") && !dl_is_offline(503, "{}") && !dl_is_offline(200, "{\"status\":\"offline\"}") && !dl_is_offline(503, NULL));

    bool sp;
    assert(dl_detect_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc", out, sizeof(out), &sp) && sp && !strcmp(out, "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"));
    assert(dl_detect_link("https://open.spotify.com/intl-es/track/4PTG3Z6ehGkBFwjybzWkR8", out, sizeof(out), &sp) && !strcmp(out, "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8"));
    assert(dl_detect_link("spotify:album:37i9dQZF1DXcBWIGoYBM5M", out, sizeof(out), &sp) && sp && !strcmp(out, "https://open.spotify.com/album/37i9dQZF1DXcBWIGoYBM5M"));
    assert(dl_detect_link("https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf&si=1", out, sizeof(out), &sp) && !sp && !strcmp(out, "https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf"));
    assert(dl_detect_link("https://www.youtube.com/watch?v=dQw4w9WgXcQ", out, sizeof(out), &sp) && !strcmp(out, "https://music.youtube.com/watch?v=dQw4w9WgXcQ"));
    assert(dl_detect_link("https://youtu.be/dQw4w9WgXcQ?si=abc", out, sizeof(out), &sp) && !sp && !strcmp(out, "https://music.youtube.com/watch?v=dQw4w9WgXcQ"));
    assert(dl_detect_link("https://youtu.be/dQw4w9WgXcQ?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf", out, sizeof(out), &sp) && !strcmp(out, "https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf"));
    assert(!dl_detect_link("https://youtu.be/corto", out, sizeof(out), &sp));
    assert(!dl_detect_link("https://youtu.be/dQw4w9WgXcQxx", out, sizeof(out), &sp));
    const char *bad[] = { "", "hola", "-h", "file:///etc/passwd", "https://open.spotify.com.evil.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
                          "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M --output /etc", "https://music.youtube.com/playlist?list=RDCLAK5uy_abcdefghij",
                          "https://open.spotify.com/artist/37i9dQZF1DXcBWIGoYBM5M", "https://open.spotify.com/playlist/corto", "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M:x" };
    for (size_t i = 0; i < sizeof(bad) / sizeof(*bad); i++) assert(!dl_detect_link(bad[i], out, sizeof(out), &sp));

    assert(strstr(dl_http_message(503), "apagado") && strstr(dl_http_message(401), "API key"));
    assert(strstr(dl_http_message(404), "dirección") && strstr(dl_http_message(502), "Netlify") && strstr(dl_http_message(504), "prueba otra vez"));

    /* playlists */
    pl_clear();
    int a = pl_create("  Rock [90s] "), b = pl_create("rock90s");
    assert(a == 0 && !strcmp(g_playlists[0].name, "Rock 90s") && b == 1 && pl_create("ROCK 90S") == -1 && pl_create("   ") == -1);
    assert(pl_add(a, "sdmc:/Music/a.mp3") && pl_add(a, "sdmc:/Music/b.mp3") && !pl_add(a, "sdmc:/Music/a.mp3") && !pl_add(a, "x\ny") && !pl_add(9, "x"));
    char *text = pl_format();
    assert(!strcmp(text, "[Rock 90s]\nsdmc:/Music/a.mp3\nsdmc:/Music/b.mp3\n[rock90s]\n"));
    pl_parse("huerfana\n[Uno]\r\nsdmc:/x.mp3\r\n\r\nsdmc:/y.mp3\nsdmc:/x.mp3\n[Dos]\n[Uno]\nsdmc:/z.mp3\n");
    assert(g_playlistCount == 2 && g_playlists[0].count == 3 && !strcmp(g_playlists[0].paths[2], "sdmc:/z.mp3") && g_playlists[1].count == 0);
    pl_remove_song(0, 0);
    assert(g_playlists[0].count == 2 && !strcmp(g_playlists[0].paths[0], "sdmc:/y.mp3"));
    pl_delete(0);
    assert(g_playlistCount == 1 && !strcmp(g_playlists[0].name, "Dos"));
    pl_add(0, "sdmc:/q.mp3");
    assert(pl_save("/tmp/pl_test.txt") && pl_load("/tmp/pl_test.txt") && g_playlistCount == 1 && g_playlists[0].count == 1);
    for (int i = 0; i < PL_MAX + 3; i++) {
        char nm[20];
        snprintf(nm, sizeof(nm), "L%d", i);
        pl_create(nm);
    }
    assert(g_playlistCount == PL_MAX);
    free(text);
    pl_clear();
    puts("dl ok");
    return 0;
}
