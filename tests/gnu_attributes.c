/* Layout attributes: aligned, packed and machine modes. */
void abort(void);

struct packed_fields {
    char c;
    int i __attribute__((packed));
    short s __attribute__((aligned(2), packed));
};
struct __attribute__((packed)) packed_record {
    char c;
    long l;
};
struct over_aligned {
    char c;
} __attribute__((aligned(16)));
struct member_aligned {
    char c;
    int i __attribute__((aligned(8)));
};
typedef unsigned int u8 __attribute__((mode(QI)));
typedef int si __attribute__((mode(SI)));

static char global_buffer[3] __attribute__((aligned(32)));

int main(void) {
    char before;
    char local_buffer[5] __attribute__((aligned(16)));
    struct packed_fields p = {1, 2, 3};
    (void)before;
    if (sizeof(struct packed_fields) != 8 || __builtin_offsetof(struct packed_fields, i) != 1) abort();
    if (__builtin_offsetof(struct packed_fields, s) != 6 || p.i != 2 || p.s != 3) abort();
    if (sizeof(struct packed_record) != 1 + sizeof(long)) abort();
    if (sizeof(struct over_aligned) != 16 || _Alignof(struct over_aligned) != 16) abort();
    if (__builtin_offsetof(struct member_aligned, i) != 8) abort();
    if (sizeof(u8) != 1 || sizeof(si) != 4 || (u8)257 != 1) abort();
    if ((unsigned long)global_buffer % 32 || (unsigned long)local_buffer % 16) abort();
    return 0;
}
