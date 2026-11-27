#if L'漢' != 0x6f22 || L'\0' != 0
#error unexpected wide value
#endif
int *message = L"漢" "字";
unsigned short units[] = u"\U00010437";
struct tail { long length; unsigned char bytes[0]; };
int main(void) {
    int local[2] = {L'漢', L'字'};
    return message[0] != local[0] || message[1] != local[1] || message[2]
        || sizeof(units) != 6 || units[0] != 0xd801 || units[1] != 0xdc37
        || sizeof(struct tail) != sizeof(long);
}
