extern int counter;
int counter;
int counter = -2;
static char bytes[4];
static char mark = 257;
void fill(char *p) {
    *p++ = 'A';
    *p = '\x42';
    return;
}
int main(void) {
    fill(bytes);
    int *alias = &counter;
    if (++*alias != -1 || counter != -1) return 1;
    if (mark != 1 || bytes[0] != 65 || bytes[1] != 66 || bytes[2]) return 2;
    char *s = "a\0" "bc";
    return s[0] != 'a' || s[1] || s[2] != 'b' || s[3] != 'c' || s[4];
}
