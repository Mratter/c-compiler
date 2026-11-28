typedef struct node Node;
struct node { char tag; Node *next; unsigned short samples[3]; };
union value { long number; unsigned char bytes[8]; };
static Node chain[2] = {{'A', 0, {3, 4}}, {'B', 0, {5}}};
static char name[] = "nodes";
int main(void) {
    Node local = chain[1];
    union value v = {0x1234};
    Node *p = chain;
    if (sizeof(Node) != (sizeof(void *) == 8 ? 24 : 16) || sizeof(v) != 8 || sizeof(chain) != 2 * sizeof(Node)) return 1;
    p->next = &local;
    p->next->samples[2] = 91;
    if (local.tag != 'B' || local.samples[0] != 5 || local.samples[1]) return 2;
    if (local.samples[2] != 91 || chain[1].samples[2]) return 3;
    if (v.bytes[0] != 0x34 || v.bytes[1] != 0x12) return 4;
    { struct node { int x; } pair = {7}; if (sizeof(pair)!=4 || pair.x!=7) return 5; }
    char text[5] = {"abc"};
    int a[][2] = {{2}, {3, 4}};
    if (text[3] || text[4] || a[0][1] || a[1][1] != 4 || sizeof(a) != 16) return 6;
    return sizeof(name)!=6 || name[4]!='s';
}
