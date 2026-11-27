#define WIDTH (2 + 1)
int *advance(int *p, int delta) {
    return p + delta;
}
char narrow(char x) { return x; }

int main(void) {
    int a[3], *end = a + WIDTH, *p = end;
    int **alias = &p;
    a[0] = 8;
    a[1] = 13;
    a[2] = 21;
    if (*--p != 21 || *p-- != 21 || **alias != 13) return 1;
    if (*advance(p, -1) != 8 || 2[a] != 21) return 2;
    if (p >= end || !(p && end) || !(&a[0] == a)) return 3;
    char bytes[2];
    bytes[1] = 45;
    bytes[0] = 255;
    if (bytes[0] != -1 || ++bytes[0] != 0 || bytes[1] != 45) return 4;
    return narrow(255) + 1;
}
