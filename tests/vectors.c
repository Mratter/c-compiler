/* GNU vector types: lane-wise arithmetic, comparisons, broadcasts, casts and subscripts. */
void abort(void);

typedef int v4si __attribute__((vector_size(16)));
typedef float v4sf __attribute__((vector_size(16)));
typedef short v8hi __attribute__((vector_size(16)));
typedef long long v2di __attribute__((vector_size(16)));

static v4si add(v4si a, v4si b) { return a + b; }

int main(void) {
    v4si a = {1, 2, 3, 4}, b = {10, 20, 30, 40};
    v4si c = add(a, b) * 2 - a;
    for (int i = 0; i < 4; i++)
        if (c[i] != (a[i] + b[i]) * 2 - a[i]) abort();
    v4si m = a > (v4si){2, 2, 2, 2};
    if (m[0] != 0 || m[1] != 0 || m[2] != -1 || m[3] != -1) abort();
    v4si s = a << 1;
    s += 1;
    if (s[3] != 9 || (~s)[0] != -4 || (-s)[1] != -5) abort();
    v4sf f = {1.5f, 2.5f, -1.0f, 0.0f};
    f = f * 2.0f;
    if (f[0] != 3.0f || f[2] != -2.0f) abort();
    v2di wide = (v2di)a;
    if (wide[0] != (2LL << 32 | 1)) abort();
    v8hi h = (v8hi)b;
    if (h[2] != 20 || h[3] != 0) abort();
    if (sizeof(v4si) != 16 || _Alignof(v4si) != 16) abort();
    union { v4si v; int i[4]; } u = {a};
    if (u.i[3] != 4) abort();
    return 0;
}
