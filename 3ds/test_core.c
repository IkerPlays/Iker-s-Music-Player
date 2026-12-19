#include "source/core.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static int has(Query *q, int n, const char *t, const char *a)
{
    for (int i = 0; i < n; i++)
        if (!strcasecmp(q[i].title, t) && !strcasecmp(q[i].artist, a)) return 1;
    return 0;
}

int main(void)
{
    Lrc l;
    assert(lrc_parse("[offset:500]\n[00:10.00][00:30.50]hola\n[00:20]adios\r\n", &l));
    assert(l.count == 3 && l.lines[0].ms == 9500 && !strcmp(l.lines[1].text, "adios"));
    assert(lrc_active(&l, 0) == -1 && lrc_active(&l, 20000) == 1);
    lrc_free(&l);

    {
        const char *hostile[] = {
            "[99999999999999999999:00]x", "[2147483647:59.9]x", "[offset:-2147483648][00:01]x",
            "[offset:2147483647][00:01]x", "[00:10.00", "[[[[00:10]]]]", "[00:nan]x", "[00:inf]x",
            "[00:01][00:02][00:03][00:04][00:05][00:06][00:07][00:08][00:09][00:10][00:11][00:12][00:13][00:14][00:15][00:16][00:17][00:18]x",
            "", "\n\n\n", "[00:00]", "[00:01]\xff\xfe\x80", NULL };
        for (int i = 0; hostile[i]; i++) {
            Lrc h;
            lrc_parse(hostile[i], &h);
            for (int k = 0; k < h.count; k++) assert(h.lines[k].ms >= 0);
            lrc_active(&h, 5000);
            lrc_free(&h);
        }
        assert(lrc_parse("[00:02]b\n[00:01]a", &l) && l.lines[0].ms == 1000);
        lrc_free(&l);
    }

    Query q[MAX_QUERIES];
    int n = text_queries("", "", "01. Luis Fonsi - Despacito ft. Daddy Yankee (Official Video).mp3", q);
    assert(has(q, n, "Despacito", "Luis Fonsi"));
    n = text_queries("", "<unknown>", "y2mate.com_Quevedo_-_Columbia_letra_acortada.mp3", q);
    assert(has(q, n, "Columbia", "Quevedo"));

    assert(text_similarity("Despaci", "Despacito") > 0.8f);
    assert(text_similarity("Corazón partío", "corazon partio") > 0.99f);
    n = text_queries("", "", "Track 05 - Daft Punk - Instant Crush.mp3", q);
    assert(has(q, n, "Instant Crush", "Daft Punk"));
    n = text_queries("", "", "Pista 3. Quevedo - Columbia.mp3", q);
    assert(has(q, n, "Columbia", "Quevedo"));
    n = text_queries("", "", "Track Star - Mooski.mp3", q);
    assert(has(q, n, "Track Star", "Mooski"));
    n = text_queries("", "", "Daft Punk - Random Access Memories - 05 - Instant Crush.mp3", q);
    assert(has(q, n, "Instant Crush", "Daft Punk"));
    n = text_queries("", "", "Billie Eilish - bad guy (Official Music Video) Billie Eilish.mp3", q);
    assert(has(q, n, "bad guy", "Billie Eilish"));
    n = text_queries("", "", "y2mate.com - Kendrick Lamar - HUMBLE._v8.mp3", q);
    assert(has(q, n, "HUMBLE", "Kendrick Lamar") || has(q, n, "HUMBLE.", "Kendrick Lamar"));
    n = text_queries("", "", "Juice WRLD - Lucid Dreams (Dir. by @_ColeBennett_).mp3", q);
    assert(has(q, n, "Lucid Dreams", "Juice WRLD"));
    n = text_queries("", "", "y2mate.com - Quevedo - BZRP Session 52 (letra) acortada.mp3", q);
    assert(has(q, n, "Bzrp Music Sessions, Vol. 52", "Quevedo"));
    assert(text_score(&q[0], "Quevedo: Bzrp Music Sessions, Vol. 52", "Bizarrap, Quevedo", 95, 200) >= SCORE_ACCEPT);
    assert(text_score(&q[0], "Bzrp Music Sessions, Vol. 53", "Bizarrap, Shakira", 95, 210) < SCORE_ACCEPT);

    n = text_queries("", "", "Coldplay - Yellow cut.mp3", q);
    assert(has(q, n, "Yellow", "Coldplay"));

    n = text_queries("", "", "A Minecraft Movie Soundtrack _ Zero to Hero (Official Lyric Video) - BENEE _ WaterTower Music [B-yZJClWmUc].mp3", q);
    assert(has(q, n, "Zero to Hero", "BENEE"));
    assert(has(q, n, "Zero to Hero", ""));
    for (int i = 0; i < n; i++) assert(!strstr(q[i].title, "B-yZJ") && !strstr(q[i].artist, "B-yZJ"));
    n = text_queries("", "", "Random - Full layout (GDGT FFA - R3) [rKYkv1-MDKc].mp3", q);
    assert(has(q, n, "Random", ""));
    for (int i = 0; i < n; i++) assert(!strstr(q[i].title, "rKYkv1"));
    Query only = { "Random", "" };
    assert(text_score(&only, "Random", "Sobrem", 150, 150) >= SCORE_ACCEPT);
    assert(text_score(&only, "Random", "Sobrem", 100, 150) >= SCORE_ACCEPT); /* recortada */
    assert(text_score(&only, "Random", "Sobrem", 150, 100) < SCORE_ACCEPT); /* más larga: no vale solo por el título */
    assert(text_score(&only, "Random", "Alguien", 300, 100) < SCORE_ACCEPT);
    Query zero = { "Zero to Hero", "BENEE" };
    assert(text_score(&zero, "Zero To Hero - From A Minecraft Movie Soundtrack", "BENEE", 150, 150) >= SCORE_ACCEPT);

    n = text_queries("", "", "Bad Bunny: Tití Me Preguntó (Video Oficial).mp3", q);
    assert(has(q, n, "Tití Me Preguntó", "Bad Bunny"));

    Query c = { "Columbia", "Quevedo" };
    assert(text_score(&c, "Columbia", "Quevedo", 95, 190) >= SCORE_ACCEPT);
    assert(text_score(&c, "Yellow", "Quevedo", 190, 190) == 0);

    assert(version_newer("v1.0.10", "1.0.9") && version_newer("1.1.0", "1.1.0-dev.4"));
    assert(version_newer("1.1.0-dev.1", "1.0.0") && !version_newer("v1.0.0", "1.0.0"));
    puts("core 3DS: bien");
    return 0;
}
