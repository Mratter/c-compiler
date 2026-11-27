#define OFFSET 5
#define HEADER "include/operations.h"
#include HEADER
#include "include/operations.h"

int main(void) {
    return add_offset(TWICE(
        PLUS(2, 3))) != 15;
}
