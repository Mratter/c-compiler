/* Variable length arrays: run-time bounds, sizeof and constant inner dimensions. */
void abort(void);
int deep(int n);

static int sum(int n) {
    int a[n];
    for (int i = 0; i < n; i++) a[i] = i * i;
    int total = 0;
    for (int i = 0; i < n; i++) total += a[i];
    return total + (int)(sizeof a / sizeof a[0]);
}

static int rows(int n) {
    int grid[n][3];
    for (int i = 0; i < n; i++)
        for (int j = 0; j < 3; j++) grid[i][j] = i + j;
    int (*row)[3] = grid;
    return row[n - 1][2] + (int)sizeof grid;
}

int main(void) {
    if (sum(10) != 285 + 10) abort();
    if (rows(4) != 3 + 2 + 4 * 3 * 4) abort();
    if (deep(1000) != 200000) abort();
    for (int k = 1; k < 50; k++) {
        char buffer[k + 1];
        buffer[k] = 7;
        if (buffer[k] != 7 || sizeof buffer != (unsigned long)k + 1) abort();
    }
    return 0;
}

/* Each iteration frees the previous iteration's array. */
int deep(int n) {
    int total = 0;
    for (int i = 0; i < 200000; i++) {
        int big[n];
        big[0] = i;
        big[n - 1] = 1;
        total += big[n - 1];
        if (i % 2) continue;
    }
    return total;
}
