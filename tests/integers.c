int six(int a, int b, int c, int d, int e, int f) {
    return a - b + c - d + e - f;
}

int fib(int n) {
    if (n < 2) return n;
    return fib(n - 1) + fib(n - 2);
}

int main(void) {
    int x = 0, y = 7;
    if (0 && (x = 1)) return 1;
    if (!(y || (x = 2)) || x) return 2;
    { int y = 5; x = y; }
    if (x != 5 || y != 7) return 3;
    if (six(2, fib(5), 7, 3, 2, 1) != 2) return 4;
    if ((-7 / 3) != -2 || (-7 % 3) != -1) return 5;
    for (x = 0; x < 5; x = x + 1) y = y - 1;
    do { y = y - 1; } while (y > 0);
    return y;
}
