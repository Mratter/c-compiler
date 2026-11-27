#define BONUS (2u + 2u)

unsigned score(unsigned x) {
    unsigned a = x + 1u;
    if (x & 1u)
        a *= 3u;
    return a + BONUS;
}
