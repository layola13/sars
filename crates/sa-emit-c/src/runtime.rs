pub fn runtime_source(heap_size: usize) -> String {
    format!(
        r#"/* sars native runtime shim - generated, do not edit */
#include <stdint.h>
#include <stddef.h>
#include <unistd.h>
#include <stdlib.h>
#include <stdio.h>
#include <errno.h>

#define sa_ok_val(v) (v)
#define sa_ok_none() 0

static uint8_t sa_heap_buf[{heap}];
static size_t sa_heap_off = 0;

static void sa_panic(void) {{ _Exit(1); }}

typedef struct {{
    uint64_t fn;
    double arg;
}} sa_js_evt;
static sa_js_evt sa_js_q[32];
static uint64_t sa_js_q_head = 0;
static uint64_t sa_js_q_tail = 0;
static uint64_t sa_js_cb = 0;
static const uint8_t sa_js_user[] = "sars";

/* sa_alloc block layout: 16-byte header before the returned pointer:
 * [0..8) usable size (rounded to 16), [8..16) magic "SARSALLO".
 * realloc reads the header to know how much of the old block to copy. */
static uint8_t *sa_alloc(uint64_t bytes) {{
    size_t n = (size_t)((bytes + 15u) & ~(uint64_t)15u);
    size_t total;
    uint8_t *p;
    if (n == 0) n = 16;
    total = n + 16;
    if (sa_heap_off > sizeof(sa_heap_buf) ||
        total > sizeof(sa_heap_buf) - sa_heap_off) sa_panic();
    p = sa_heap_buf + sa_heap_off;
    sa_heap_off += total;
    *(uint64_t *)(void *)p = (uint64_t)n;
    *(uint64_t *)(void *)(p + 8) = 0x4F4C4C4153524153ULL;
    return p + 16;
}}

static void sa_print_bytes(const uint8_t *p, uint64_t len) {{
    uint64_t off = 0;
    while (off < len) {{
        ssize_t w = write(1, p + off, (size_t)(len - off));
        if (w <= 0) return;
        off += (uint64_t)w;
    }}
}}

static int64_t sa_bitcast_i64_f64(double x) {{
    union {{ uint64_t u; double d; }} v;
    v.d = x; return (int64_t)v.u;
}}
static double sa_bitcast_f64_i64(int64_t x) {{
    union {{ uint64_t u; double d; }} v;
    v.u = (uint64_t)x; return v.d;
}}
static int32_t sa_bitcast_f32_i32(float x) {{
    union {{ uint32_t u; float f; }} v;
    v.f = x; return (int32_t)v.u;
}}
static float sa_bitcast_i32_f32(int32_t x) {{
    union {{ uint32_t u; float f; }} v;
    v.u = (uint32_t)x; return v.f;
}}
"#,
        heap = heap_size
    )
}

pub fn extern_helpers_source() -> &'static str {
    r#"/* deterministic staged host bindings for C-backend externs */
#include <string.h>

typedef struct {
    uint8_t *p;
    uint64_t n;
    uint64_t off;
} sa_ext_obj;
static sa_ext_obj sa_ext_objs[64];
static uint64_t sa_ext_obj_next = 1;
static uint64_t sa_ext_fd_next = 3;
static uint64_t sa_ext_thr_next = 1;

#define SA_EXT_PTR(h) ((uint8_t *)(uintptr_t)(h))
#define SA_EXT_ID(p) ((uint64_t)(uintptr_t)(p))

static uint64_t sa_ext_obj_new(uint8_t *p, uint64_t n) {
    uint64_t id = sa_ext_obj_next++;
    if (id == 0 || id >= 64) sa_panic();
    sa_ext_objs[id].p = p;
    sa_ext_objs[id].n = n;
    sa_ext_objs[id].off = 0;
    return id;
}
static sa_ext_obj *sa_ext_obj_get(uint64_t h) {
    if (h == 0 || h >= 64) return (sa_ext_obj *)0;
    return &sa_ext_objs[(size_t)h];
}
static uint64_t sa_ext_obj_drop(uint64_t h) {
    if (h == 0 || h >= 64) return 0;
    sa_ext_objs[(size_t)h].p = (uint8_t *)0;
    sa_ext_objs[(size_t)h].n = 0;
    sa_ext_objs[(size_t)h].off = 0;
    return 0;
}

typedef struct {
    uint8_t *p;
    uint64_t n;
} sa_ext_buf;
static sa_ext_buf sa_ext_bufs[64];
static uint64_t sa_ext_buf_next = 1;

static uint64_t sa_ext_buf_new(const uint8_t *src, uint64_t n) {
    uint64_t id = sa_ext_buf_next++;
    uint8_t *p;
    if (id == 0 || id >= 64) sa_panic();
    p = sa_alloc(n == 0 ? 1 : n);
    if (n != 0) memcpy(p, src, (size_t)n);
    sa_ext_bufs[(size_t)id].p = p;
    sa_ext_bufs[(size_t)id].n = n;
    return id;
}
static sa_ext_buf *sa_ext_buf_get(uint64_t h) {
    if (h == 0 || h >= 64) return (sa_ext_buf *)0;
    return &sa_ext_bufs[(size_t)h];
}
static uint64_t sa_ext_buf_take(uint8_t *p, uint64_t n) {
    uint64_t id = sa_ext_buf_next++;
    if (id == 0 || id >= 64) sa_panic();
    sa_ext_bufs[(size_t)id].p = p;
    sa_ext_bufs[(size_t)id].n = n;
    return id;
}

typedef struct {
    const uint8_t *name;
    uint64_t name_len;
    const uint8_t *filename;
    uint64_t filename_len;
    const uint8_t *ctype;
    uint64_t ctype_len;
    const uint8_t *body;
    uint64_t body_len;
    const uint8_t *hdr;
    uint64_t hdr_len;
} sa_mp_part;
typedef struct {
    int kind;
    uint8_t boundary[64];
    uint64_t boundary_len;
    sa_mp_part parts[16];
    uint64_t count;
    uint8_t *data;
    uint64_t len;
} sa_mp_rec;
static sa_mp_rec sa_mps[64];
static uint64_t sa_mp_next = 1;

static uint64_t sa_mp_new(int kind) {
    uint64_t id = sa_mp_next++;
    if (id == 0 || id >= 64) sa_panic();
    memset(&sa_mps[(size_t)id], 0, sizeof(sa_mp_rec));
    sa_mps[(size_t)id].kind = kind;
    return id;
}
static sa_mp_rec *sa_mp_get(uint64_t h) {
    if (h == 0 || h >= 64) return (sa_mp_rec *)0;
    return &sa_mps[(size_t)h];
}
static int64_t sa_ext_find(const uint8_t *hay, uint64_t hn, const uint8_t *needle, uint64_t nn) {
    uint64_t i;
    if (nn == 0 || nn > hn) return -1;
    for (i = 0; i + nn <= hn; i++) {
        uint64_t j = 0;
        while (j < nn && hay[i + j] == needle[j]) j++;
        if (j == nn) return (int64_t)i;
    }
    return -1;
}
static uint64_t sa_mp_copy_out(const uint8_t *src, uint64_t len, uint8_t *out, uint64_t cap, uint8_t *out_len) {
    if (out_len != (uint8_t *)0) *(uint64_t *)(void *)out_len = len;
    if (cap < len) return 9;
    if (len != 0 && out != (uint8_t *)0) memcpy(out, src, (size_t)len);
    return 0;
}
static void sa_mp_set_boundary(sa_mp_rec *r, const uint8_t *ct, uint64_t n) {
    const uint8_t key[] = {'b','o','u','n','d','a','r','y','='};
    int64_t k = sa_ext_find(ct, n, key, sizeof(key));
    uint64_t i, s, e, len;
    if (k < 0) return;
    i = (uint64_t)k + sizeof(key);
    while (i < n && (ct[i] == ' ' || ct[i] == '\t')) i++;
    s = i;
    while (i < n && ct[i] != ';' && ct[i] != '\r' && ct[i] != '\n' && ct[i] != ' ' && ct[i] != '\t') i++;
    e = i;
    if (e > s && ct[s] == '"' && ct[e - 1] == '"') { s++; e--; }
    len = e - s;
    if (len > 63) len = 63;
    memcpy(r->boundary, ct + s, (size_t)len);
    r->boundary[(size_t)len] = 0;
    r->boundary_len = len;
}
static void sa_mp_parse_into(sa_mp_rec *r, const uint8_t *body, uint64_t n) {
    uint8_t delim[70];
    uint64_t dl = 0, pos = 0;
    const uint8_t crlf2[] = {'\r','\n','\r','\n'};
    const uint8_t nk[] = {';',' ','n','a','m','e','=','"'};
    const uint8_t fk[] = {';',' ','f','i','l','e','n','a','m','e','=','"'};
    delim[dl++] = '-'; delim[dl++] = '-';
    if (r->boundary_len != 0) {
        uint64_t i;
        for (i = 0; i < r->boundary_len; i++) delim[dl++] = r->boundary[(size_t)i];
    }
    while (pos < n && r->count < 16) {
        int64_t d = sa_ext_find(body + pos, n - pos, delim, dl);
        uint64_t seg, end;
        int64_t d2;
        if (d < 0) break;
        seg = pos + (uint64_t)d + dl;
        if (seg + 1 < n && body[(size_t)seg] == '-' && body[(size_t)(seg + 1)] == '-') break;
        if (seg + 1 < n && body[(size_t)seg] == '\r' && body[(size_t)(seg + 1)] == '\n') seg += 2;
        d2 = sa_ext_find(body + seg, n - seg, delim, dl);
        end = d2 < 0 ? n : seg + (uint64_t)d2;
        if (end >= 2 && body[(size_t)(end - 1)] == '\n' && body[(size_t)(end - 2)] == '\r') end -= 2;
        if (end > seg) {
            int64_t cut = sa_ext_find(body + seg, end - seg, crlf2, sizeof(crlf2));
            if (cut >= 0) {
                sa_mp_part *p = &r->parts[(size_t)r->count];
                uint64_t hs = seg, he = seg + (uint64_t)cut, lp;
                p->hdr = body + hs;
                p->hdr_len = he - hs;
                p->body = body + he + 4;
                p->body_len = end - (he + 4);
                lp = hs;
                while (lp < he) {
                    uint64_t le = lp, vs, ve;
                    while (le < he && !(body[(size_t)le] == '\r' && le + 1 < he && body[(size_t)(le + 1)] == '\n')) le++;
                    vs = lp;
                    while (vs < le && body[(size_t)vs] != ':') vs++;
                    if (vs < le) {
                        vs++;
                        while (vs < le && body[(size_t)vs] == ' ') vs++;
                        ve = le;
                        while (ve > vs && (body[(size_t)(ve - 1)] == ' ' || body[(size_t)(ve - 1)] == '\r')) ve--;
                        if (le - lp >= 13 && memcmp(body + lp, "Content-Type:", 13) == 0) {
                            p->ctype = body + vs;
                            p->ctype_len = ve - vs;
                        } else {
                            int64_t f = sa_ext_find(body + lp, le - lp, fk, sizeof(fk));
                            if (f >= 0) {
                                uint64_t s = lp + (uint64_t)f + sizeof(fk);
                                uint64_t e = s;
                                while (e < le && body[(size_t)e] != '"') e++;
                                p->filename = body + s;
                                p->filename_len = e - s;
                            }
                            f = sa_ext_find(body + lp, le - lp, nk, sizeof(nk));
                            if (f >= 0) {
                                uint64_t s = lp + (uint64_t)f + sizeof(nk);
                                uint64_t e = s;
                                while (e < le && body[(size_t)e] != '"') e++;
                                p->name = body + s;
                                p->name_len = e - s;
                            }
                        }
                    }
                    lp = le + 2;
                    if (lp > he) lp = he;
                }
                r->count++;
            }
        }
        pos = end;
        if (d2 < 0) break;
    }
}
static void sa_mp_finish(sa_mp_rec *r) {
    uint64_t cap = 64, i, k = 0;
    uint8_t *buf;
    const uint8_t cd[] = {'C','o','n','t','e','n','t','-','D','i','s','p','o','s','i','t','i','o','n',':',' ','f','o','r','m','-','d','a','t','a',';',' ','n','a','m','e','=','"'};
    const uint8_t fn[] = {';',' ','f','i','l','e','n','a','m','e','=','"'};
    const uint8_t ct[] = {'C','o','n','t','e','n','t','-','T','y','p','e',':'};
    const uint8_t quote[] = {'"'};
    const uint8_t crlf[] = {'\r','\n'};
    const uint8_t blank[] = {'\r','\n'};
    for (i = 0; i < r->count; i++) {
        sa_mp_part *p = &r->parts[(size_t)i];
        cap += r->boundary_len + 160 + p->name_len + p->filename_len + p->ctype_len + p->body_len;
    }
    buf = sa_alloc(cap);
    for (i = 0; i < r->count; i++) {
        sa_mp_part *p = &r->parts[(size_t)i];
        uint64_t j;
        buf[k++] = '-'; buf[k++] = '-';
        for (j = 0; j < r->boundary_len; j++) buf[k++] = r->boundary[(size_t)j];
        memcpy(buf + k, cd, sizeof(cd)); k += sizeof(cd);
        if (p->name_len != 0) { memcpy(buf + k, p->name, (size_t)p->name_len); k += p->name_len; }
        if (p->filename_len != 0) {
            memcpy(buf + k, fn, sizeof(fn)); k += sizeof(fn);
            memcpy(buf + k, p->filename, (size_t)p->filename_len); k += p->filename_len;
        }
        memcpy(buf + k, quote, sizeof(quote)); k += sizeof(quote);
        memcpy(buf + k, crlf, sizeof(crlf)); k += sizeof(crlf);
        if (p->ctype_len != 0) {
            uint64_t j2;
            memcpy(buf + k, ct, sizeof(ct)); k += sizeof(ct);
            for (j2 = 0; j2 < p->ctype_len; j2++) buf[k++] = p->ctype[(size_t)j2];
            buf[k++] = '\r'; buf[k++] = '\n';
        }
        memcpy(buf + k, blank, sizeof(blank)); k += sizeof(blank);
        if (p->body_len != 0) { memcpy(buf + k, p->body, (size_t)p->body_len); k += p->body_len; }
        buf[k++] = '\r'; buf[k++] = '\n';
    }
    buf[k++] = '-'; buf[k++] = '-';
    for (i = 0; i < r->boundary_len; i++) buf[k++] = r->boundary[(size_t)i];
    buf[k++] = '\r'; buf[k++] = '\n';
    r->data = buf;
    r->len = k;
}
static uint64_t sa_ext_buf_drop(uint64_t h) {
    sa_ext_buf *b = sa_ext_buf_get(h);
    if (b == (sa_ext_buf *)0) return 0;
    b->p = (uint8_t *)0;
    b->n = 0;
    return 0;
}
static uint64_t sa_mp_drop(uint64_t h) {
    sa_mp_rec *r = sa_mp_get(h);
    if (r == (sa_mp_rec *)0) return 0;
    r->kind = 0;
    return 0;
}
static uint64_t sa_mp_header_value(sa_mp_part *p, const uint8_t *name, uint64_t nlen, const uint8_t **out, uint64_t *out_len) {
    uint64_t i;
    if (p == (sa_mp_part *)0 || nlen == 0) return 100;
    for (i = 0; i + nlen <= p->hdr_len; i++) {
        uint64_t v, e;
        if (memcmp(p->hdr + i, name, (size_t)nlen) != 0) continue;
        v = i + nlen;
        if (v >= p->hdr_len || p->hdr[v] != ':') continue;
        v++;
        while (v < p->hdr_len && p->hdr[v] == ' ') v++;
        e = v;
        while (e < p->hdr_len && p->hdr[e] != '\r' && p->hdr[e] != '\n') e++;
        *out = p->hdr + v;
        *out_len = e - v;
        return 0;
    }
    return 100;
}
static uint64_t sa_mp_content_type(sa_mp_rec *r, uint8_t *out, uint64_t cap, uint8_t *out_len) {
    const uint8_t pre[] = {'m','u','l','t','i','p','a','r','t','/','f','o','r','m','-','d','a','t','a',';',' ','b','o','u','n','d','a','r','y','='};
    uint64_t len = sizeof(pre) + r->boundary_len;
    if (out_len != (uint8_t *)0) *(uint64_t *)(void *)out_len = len;
    if (cap < len) return 9;
    if (out == (uint8_t *)0) return 0;
    memcpy(out, pre, sizeof(pre));
    memcpy(out + sizeof(pre), r->boundary, (size_t)r->boundary_len);
    return 0;
}
/* ---- sa_std fs host bindings (DEF-sars-fs-host-stub) ----
 * Whole-file reads backed by real host file IO. Status codes mirror
 * sci sa_std consts: 0 ok, 1 invalid argument, 3 not found,
 * 5 no memory, 6 io error, 9 truncated (file exceeds max_bytes),
 * 10 permission denied. Handles are sa_ext_buf ids shared with the
 * compress/multipart buffer family; data/len/free reuse that table.
 * Paths are CWD-relative (fopen), as in sci (sio.cwd()). Paths of
 * 4096 bytes or more are rejected (1) rather than truncated. */
static int32_t sa_fs_open_cpath(const uint8_t *path, uint64_t path_len, const char *mode, FILE **out) {
    char cpath[4096];
    *out = (FILE *)0;
    if (path == (const uint8_t *)0 || path_len >= 4096) return 1;
    memcpy(cpath, path, (size_t)path_len);
    cpath[path_len] = 0;
    *out = fopen(cpath, mode);
    if (*out == (FILE *)0) {
        if (errno == ENOENT) return 3;
        if (errno == EACCES) return 10;
        return 6;
    }
    return 0;
}

static int32_t sa_fs_read_whole(const uint8_t *path, uint64_t path_len, uint64_t max_bytes, uint8_t **out_buf, uint64_t *out_len) {
    FILE *f;
    uint8_t tmp[65536];
    uint8_t *buf = (uint8_t *)0;
    uint64_t cap = 0, n = 0;
    int32_t st;
    *out_buf = (uint8_t *)0;
    *out_len = 0;
    st = sa_fs_open_cpath(path, path_len, "rb", &f);
    if (st != 0) return st;
    while (1) {
        size_t got = fread(tmp, 1, sizeof(tmp), f);
        if (got != 0) {
            uint64_t nn = n + (uint64_t)got;
            uint8_t *nb;
            if (nn > max_bytes) { free(buf); fclose(f); return 9; }
            if (nn > cap) {
                uint64_t ncap = cap == 0 ? 65536 : cap;
                while (ncap < nn) {
                    if (ncap > (uint64_t)-1 / 2) { ncap = nn; break; }
                    ncap *= 2;
                }
                nb = (uint8_t *)realloc(buf, (size_t)ncap);
                if (nb == (uint8_t *)0) { free(buf); fclose(f); return 5; }
                buf = nb;
                cap = ncap;
            }
            memcpy(buf + n, tmp, got);
            n = nn;
        }
        if (got < sizeof(tmp)) {
            if (ferror(f)) { free(buf); fclose(f); return 6; }
            break;
        }
    }
    fclose(f);
    *out_buf = buf;
    *out_len = n;
    return 0;
}

static int sa_fs_utf8_valid(const uint8_t *p, uint64_t n) {
    uint64_t i = 0;
    while (i < n) {
        uint8_t c = p[i];
        uint64_t extra;
        uint32_t cp, min;
        if (c < 0x80) { i++; continue; }
        else if ((c & 0xE0) == 0xC0) { extra = 1; cp = c & 0x1F; min = 0x80; }
        else if ((c & 0xF0) == 0xE0) { extra = 2; cp = c & 0x0F; min = 0x800; }
        else if ((c & 0xF8) == 0xF0) { extra = 3; cp = c & 0x07; min = 0x10000; }
        else return 0;
        if (i + extra >= n) return 0;
        {
            uint64_t j;
            for (j = 1; j <= extra; j++) {
                uint8_t cc = p[i + j];
                if ((cc & 0xC0) != 0x80) return 0;
                cp = (cp << 6) | (uint32_t)(cc & 0x3F);
            }
        }
        if (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return 0;
        i += extra + 1;
    }
    return 1;
}

static void sa_fs_b64_encode(const uint8_t *src, uint64_t n, uint8_t *dst) {
    static const char tab[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    uint64_t i = 0, o = 0;
    while (i + 3 <= n) {
        uint32_t v = ((uint32_t)src[i] << 16) | ((uint32_t)src[i + 1] << 8) | (uint32_t)src[i + 2];
        dst[o++] = (uint8_t)tab[(v >> 18) & 63];
        dst[o++] = (uint8_t)tab[(v >> 12) & 63];
        dst[o++] = (uint8_t)tab[(v >> 6) & 63];
        dst[o++] = (uint8_t)tab[v & 63];
        i += 3;
    }
    if (i < n) {
        uint32_t v = (uint32_t)src[i] << 16;
        if (i + 1 < n) v |= (uint32_t)src[i + 1] << 8;
        dst[o++] = (uint8_t)tab[(v >> 18) & 63];
        dst[o++] = (uint8_t)tab[(v >> 12) & 63];
        dst[o++] = (uint8_t)((i + 1 < n) ? tab[(v >> 6) & 63] : '=');
        dst[o++] = (uint8_t)'=';
    }
}

static uint8_t sa_ext_path[] = {'/', 's', 't', 'r', 'e', 'a', 'm'};
static uint8_t sa_ext_hdr[] = {'t', 'e', 'x', 't', '/', 'p', 'l', 'a', 'i', 'n'};
"#
}

pub fn fmt_helpers_source() -> &'static str {
    r#"/* sars fmt host helpers - generated, do not edit */
#include <stdio.h>

static uint64_t sa_fmt_make(const uint8_t *src, uint64_t n) {
    return sa_ext_buf_new(src, n);
}
static uint64_t sa_fmt_utoa(uint8_t *dst, uint64_t v, unsigned base, int upper) {
    const char *digits = upper ? "0123456789ABCDEF" : "0123456789abcdef";
    uint8_t tmp[80];
    uint64_t n = 0, i;
    if (v == 0) { dst[0] = (uint8_t)'0'; return 1; }
    while (v != 0) { tmp[n++] = (uint8_t)digits[v % base]; v /= base; }
    for (i = 0; i < n; i++) dst[i] = tmp[n - 1 - i];
    return n;
}
static uint64_t sa_fmt_i64_text(uint8_t *dst, int64_t v, uint32_t base, int upper) {
    unsigned b = (base == 16u || base == 17u) ? 16u : (base == 2u ? 2u : (base == 8u ? 8u : 10u));
    uint64_t n = 0, u;
    if (v < 0) { dst[n++] = (uint8_t)'-'; u = (uint64_t)(-(v + 1)) + 1u; }
    else { u = (uint64_t)v; }
    return n + sa_fmt_utoa(dst + n, u, b, upper);
}
static uint64_t sa_fmt_f64_text(uint8_t *dst, double v, uint32_t precision) {
    char tmp[512];
    int n = snprintf(tmp, sizeof(tmp), "%.*f", (int)precision, v);
    if (n < 0) n = 0;
    if ((size_t)n > sizeof(tmp)) n = (int)sizeof(tmp);
    memcpy(dst, tmp, (size_t)n);
    return (uint64_t)n;
}
static int32_t sa_fmt_write_into(const uint8_t *src, uint64_t n, uint8_t *out, uint64_t cap, uint8_t *out_len) {
    if (out_len != (uint8_t *)0) *(uint64_t *)(void *)out_len = n;
    if (cap < n) return 9;
    if (n != 0 && out != (uint8_t *)0) memcpy(out, src, (size_t)n);
    return 0;
}
"#
}
