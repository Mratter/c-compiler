extern int printf(const char *, ...);

unsigned kernel(unsigned x, unsigned y, unsigned rounds) {
    unsigned factor = 3, total = 1, temp = 0;
    if (factor == 3) factor += 4;
    else factor += x*y;
    while (rounds--) {
        unsigned p = x*y;
        temp = (total ^ x)*y + rounds;
        total = (total ^ p)*factor + (y*x);
        if (total & 1) x = x*17 + y;
        else y = y*31 + x;
    }
    return total ^ (x+y);
}
int main(void) {
    unsigned result = 0;
    for (unsigned i=0; i<256; ++i)
        result ^= kernel(71+i,9+i,2048);
    printf("%u\n",result);
    return 0;
}
