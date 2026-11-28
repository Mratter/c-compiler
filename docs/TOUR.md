# A tour of the compiler

This walk follows one translation unit through the pipeline in the order the compiler runs it. Start with [score.c](../tests/tour/score.c). It fits on one screen, has a control-flow join and depends on unsigned arithmetic. The check script captures every stage of it in [results/tour.json](../results/tour.json) with [scripts/tour.py](../scripts/tour.py), so the dumps quoted here can be compared with the recorded ones. To reproduce the walk:

```powershell
cargo run --locked -- -E tests/tour/score.c
cargo run --locked -- --dump-ast tests/tour/score.c
cargo run --locked -- -O2 --dump-ssa tests/tour/score.c
cargo run --locked -- -O2 tests/tour/score.c
cargo run --locked -- --target=wasm32 -O2 tests/tour/score.c > score.wasm
```

```c
#define BONUS (2u + 2u)

unsigned score(unsigned x) {
    unsigned a = x + 1u;
    if (x & 1u)
        a *= 3u;
    return a + BONUS;
}
```

## The pipeline at a glance

| Stage | Input | Output | Code |
| --- | --- | --- | --- |
| Driver | command line | target, dialect, optimization level | [main.rs](../src/main.rs), [target.rs](../src/target.rs) |
| Preprocessor | bytes | tokens | [preprocess.rs](../src/preprocess.rs), [macros.rs](../src/macros.rs), [condition.rs](../src/condition.rs), [lexer.rs](../src/lexer.rs) |
| Parser and type checker | tokens | typed tree per function, static data | [parser.rs](../src/parser.rs), [declarator.rs](../src/parser/declarator.rs), [initializer.rs](../src/parser/initializer.rs), [builtins.rs](../src/parser/builtins.rs), [ast.rs](../src/ast.rs) |
| Control flow | statement tree | basic blocks | [flow.rs](../src/flow.rs) |
| Direct code generator (-O0, and fallback) | tree and blocks | x86-64 assembly or a Wasm body | [x86.rs](../src/x86.rs), [wasm/function.rs](../src/wasm/function.rs) |
| SSA construction (-O2) | blocks | SSA values, phis, opaque code | [ssa.rs](../src/ssa.rs) |
| Passes | SSA | facts, aliases, live set | [analysis.rs](../src/ssa/analysis.rs), [numbering.rs](../src/ssa/numbering.rs) |
| Register allocation | SSA | registers, stack slots | [allocation.rs](../src/ssa/allocation.rs) |
| SSA code generators | SSA and allocation | x86-64 assembly or a Wasm body | [x86/ssa.rs](../src/x86/ssa.rs), [wasm/function/ssa.rs](../src/wasm/function/ssa.rs) |
| Wasm module writer | bodies, data | a `.wasm` binary | [wasm.rs](../src/wasm.rs), [wasm/binary.rs](../src/wasm/binary.rs) |

The system assembler and linker finish native programs. A WASI libc module that the project packages but does not compile runs beside the guest module for WebAssembly programs ([DEPENDENCIES.md](../DEPENDENCIES.md)).

## 1. Source to tokens

The driver selects the target before it opens the file, because the target already matters to the preprocessor: `__LP64__`, the width of `long` and the predefined type macros decide which declarations a system header produces. The dialect flags (`-fpermissive`, `-std=gnu89`, `-fgnu89-inline`) change the parser, not the preprocessor.

The lexer keeps the boundary between preprocessing tokens, so removing the comment in `int/**/x` leaves two identifiers. Macro expansion works on tokens with a set of names that are currently being expanded, so a macro that mentions itself stops after one level. `#if` evaluates with C integer semantics and does not evaluate the unused side of `&&`, `||` and `?:`, so `#if 0 && 1/0` is valid. In the example, `BONUS` becomes the tokens `( 2u + 2u )`; the additions stay visible to the parser, which matters later because constant folding happens in the optimizer, not in the preprocessor.

## 2. Declarations, types and the typed tree

The parser is recursive descent with typedef names looked up in the active scope, so one spelling can start a declaration in one block and an expression in another. Declarators are collected outward from the identifier and applied in reverse, which is how `int (*f)(void)` becomes a pointer to a function while `int *f(void)` is a function returning a pointer.

Type checking happens where the parser builds a node: `Expr::binary`, `assign`, `conditional` and `cast` insert the usual arithmetic conversions and integer promotions explicitly. Both code generators therefore see only explicit conversions and never resolve a typedef. In `score`, the tree records `a = x + 1u` in unsigned int, a test of `x & 1u`, the compound assignment rewritten as `a = a * 3u`, and the return.

Records carry a shared layout with byte offsets and bit ranges. Layout attributes (`packed`, `aligned`, `mode`) change it at definition time. Initializers walk member and array paths, including GNU range designators and static initializers for flexible array members. Floating literals are rounded once, directly to the target format: rounding a `long double` literal through the host's `double` would lose bits a program can observe.

GNU builtins that are not library calls are rewritten into ordinary C expressions by the parser ([builtins.rs](../src/parser/builtins.rs)): `__builtin_popcount` becomes the usual mask-and-add sequence, `__builtin_add_overflow` computes the exact result as two 64-bit limbs and checks that it survives a round trip through the result type, `__builtin_isnan(x)` becomes `x != x` on a temporary. Neither back end has a builtin instruction, so both get every builtin at once and the optimizer sees plain arithmetic.

Complex types and GNU vector types are records: two floating members for `_Complex`, one array of lanes for `vector_size`. The parser lowers each complex or vector operator to scalar operations on the members ([complex.rs](../src/parser/complex.rs), [vector.rs](../src/parser/vector.rs)), holding operands in temporaries where a part is read twice, so the back ends and the optimizer never see a complex or vector type. The record of two `double` members classifies for System V calls exactly like `double _Complex`, which is why calls into libm work; `long double _Complex` is the exception and returns in two x87 registers ([abi.rs](../src/x86/abi.rs)).

Variable length arrays become a pointer local filled by `alloca` and a size local that `sizeof` reads. Each declaration saves the stack pointer the first time it runs and restores it when it runs again, so a loop or a backward `goto` does not grow the stack. Label values (`&&label`) are code addresses on x86-64 and block numbers on wasm32.

## 3. Control flow

[flow.rs](../src/flow.rs) builds basic blocks backward from a continuation: an `if` creates two successors, a loop gets a head and a backedge, a `switch` maps case values to labels, and a `goto` may enter the middle of nested statements. Labels resolve to blocks after the whole body is built. Block 0 is the fall-through exit. Both back ends and the SSA builder start from this graph.

## 4. Two code generators

Every function can be compiled by the direct generator. It walks the typed tree and evaluates each expression into `rax` (x86-64) or onto the Wasm operand stack, keeping temporaries on the machine stack. It knows the whole language the parser accepts: records by value, `long double`, bit-fields, `va_arg`, `setjmp`, statement expressions. It is the only generator at -O0.

At -O2 a function that the SSA builder can represent goes through SSA instead, and the builder uses the direct generator for any expression it does not model (section 5). A function falls back entirely when it is variadic, returns a record or `long double`, calls a function that returns twice (`setjmp`, `vfork`), uses `alloca` or a variable length array, contains a statement expression or takes a label's address. `--dump-ssa` names each function that uses direct lowering.

## 5. SSA construction

[ssa.rs](../src/ssa.rs) first decides which locals become SSA values: integer, pointer, `float` and `double` locals and parameters that are not volatile and whose address is never taken. This is the mem2reg step, done at construction time rather than as a separate pass over loads and stores. Every other object keeps its frame slot and is reached through `Frame` (an address), `Load` and `Store`. Floating values are held as their bits in 64-bit values; only `FloatBinary` and `FloatCast` interpret them.

The builder then walks the blocks. Each assignment to a promoted local defines a new value. Reading a local that the current block has not defined creates a phi, and the phi's operands are filled in after all blocks exist, by reading the local at the end of each predecessor. A loop head can therefore point at its own backedge value before that value exists. `&&`, `||` and `?:` split the current block and join through a fresh variable, so a short-circuit operator is real control flow in the IR.

Expressions the IR does not model become `Opaque` instructions that hold a pointer to the tree node: calls on wasm32, `long double`, bit-fields, record values, and anything else unusual. The builder lists the promoted locals the expression reads and writes. Before the opaque code runs, the current values of the ones it reads are stored to their frame slots; after it, the ones it assigns are read back with `Reload`. The direct generator inside therefore sees the same memory it would see at -O0. This is why SSA covers almost every function instead of only the pure ones.

On x86-64, calls with up to six integer and eight floating arguments and a scalar result are `Call` instructions with arguments in registers. String literals, record copies between memory objects and volatile scalar loads have their own instructions.

For `score`, the entry block reads parameter `x` from its frame slot (`Local(4)`); `a = x + 1u` is `Binary("+", v0, 1)`; the taken arm multiplies by 3; the return block's phi `v1` selects between the two definitions of `a`, and `v5 = v1 + (2 + 2)` is the result.

## 6. Passes

[analysis.rs](../src/ssa/analysis.rs) runs sparse conditional constant propagation: each value starts unknown, becomes a constant only while every executable definition agrees, and a branch on a known constant marks only one successor edge executable. Phi operands from non-executable edges are ignored, so constants flow through branches that can never be taken. Copy propagation then removes conversions to the same type and phis whose live operands are all the same value, repeating because one removal can make another phi trivial. [numbering.rs](../src/ssa/numbering.rs) computes immediate dominators over executable edges and walks the dominator tree, reusing a pure computation (arithmetic, conversions, frame and symbol addresses) when an equal one dominates it. Loads and calls are never reused. Dead-code elimination marks values reachable from observable roots (stores, opaque code, calls, branch selectors and results) and drops the rest.

In `score`, `2 + 2` folds to 4, the duplicate constant 1 is shared, the trivial phis created by straight-line blocks become aliases of `x` and `a`, and the only phi that remains is the join of the two definitions of `a`. The test of `x & 1` still has two executable successors.

Each pass can be turned off with `--disable-ssa=constants|copies|numbering|dead|registers`. [BENCHMARKS.md](../BENCHMARKS.md) reports the size and run time of every real program with each pass disabled.

## 7. Register allocation

[allocation.rs](../src/ssa/allocation.rs) is a linear scan over live intervals. Blocks are laid out in reverse postorder and every phi, instruction and exit gets a position. Block liveness comes from a backward fixed point; a value's interval is the hull of its definition, its uses and every block boundary where it is live, and a phi's interval also covers the ends of its predecessors, where its copies are written. The hull makes the result independent of whether the layout is structured.

On x86-64 there are two pools: `r8 r9 r10 rsi rdi` survive nothing, `rbx r12 r13 r14 r15` survive calls. A value whose interval contains a call or opaque code may only use the second pool. When no register fits, the interval that ends last is evicted to the stack. Stack slots are assigned in a second scan over the spilled intervals only. The first version assigned a slot at the moment of eviction; an evicted value then shared a slot with a value that had used it earlier in its interval. Fuzz seed 20176 exposed it and SQLite crashed from the same bug; the regression test in [allocation.rs](../src/ssa/allocation.rs) checks that no two overlapping intervals share a location. `rax`, `rcx`, `rdx` and `r11` are never allocated, which keeps them free inside any instruction sequence. On wasm32 the same scan reuses i64 locals.

## 8. x86-64 emission

[x86/ssa.rs](../src/x86/ssa.rs) writes the allocated register directly where an x86 form allows (`mov r9, r8` then `add r9, 1`), folds a frame address or a base plus constant into the load or store that is its only reader, and turns a comparison read only by its block's branch into `cmp` and a conditional jump. Phi copies on an edge are one parallel assignment: a copy is emitted once no other copy still reads its destination, and the remaining cycles go through the stack. Callee-saved registers the allocation uses are saved in frame slots on entry and restored before each return.

For `score` the emitted code reads `x` into `r8d`, adds 1, tests the low bit, multiplies in the taken path, and adds 4 after the join. The prologue's byte-wise parameter store comes from the shared System V parameter code in [abi.rs](../src/x86/abi.rs), which also handles records split between integer and SSE registers, the hidden result pointer and x87 results.

## 9. WebAssembly

Structured Wasm control has no `goto`, so a function body is a loop around a binary search on a program counter local; each C block sets the counter to its successor. This handles every C `goto` at the cost of extra dispatch instructions. A statement expression gets its own nested loop with a fresh counter. SSA values live in i64 locals and floating values are reinterpreted at each operation. The module writer emits the type, import, function, table, memory, global, export, element, code and data sections with LEB128 operands. For `score` the check calls the export from Node at both parities and at the largest unsigned input, where the first addition wraps.

## 10. Running software

A guest module shares its memory and function table with the pinned WASI libc module, so libc can call a C function pointer and both sides read the same bytes. The test runner preopens the working directory so file tests can open files. The browser playground runs the compiler itself as a Wasm module in a worker and runs Lua and SQLite built by this compiler from the same sources as the native tests ([web/](../web), [build_web.py](../scripts/build_web.py)).

## Design decisions and the alternatives not taken

| Decision | Alternative considered | Why |
| --- | --- | --- |
| Promote locals while building SSA | A separate mem2reg pass over loads and stores | The builder already knows every access by local and whether its address escapes; a later pass would rediscover the same facts. |
| Opaque instructions with spill and reload | Lower every construct to SSA before optimizing anything | The direct generator already handles records, `long double`, bit-fields and `va_arg` correctly. Opaque code let whole real programs use SSA early, and each class moved into the IR once it was measured to matter (floating values, calls, string addresses, record copies, volatile loads). |
| Linear scan over interval hulls | Graph colouring with splitting | Predictable time on SQLite's large functions and simple eviction; the hull is conservative across loops. The earlier interference-graph allocator worked only on small integer functions. |
| Floating values as bits in general registers | A second register class for SSE | One allocator and one copy routine; the cost is a `movq` around each floating operation. |
| Builtins rewritten into C expressions in the parser | Builtin instructions in each back end | One implementation for two targets, and the optimizer folds them like any arithmetic. |
| A program-counter dispatch loop on Wasm | Relooper-style structuring | Every C control-flow graph works, including gotos into loops; the cost is dispatch overhead, which the browser demos tolerate. |
| System assembler and linker | Own ELF writer | Allowed by the brief at first; the Wasm writer shows the binary-writing part. |

## Questions a skeptical reader should ask

1. **What happens to a macro that expands to its own name?** It expands once; the name is in the active-expansion set during rescanning, so the inner occurrence is left as an identifier. [macros.rs](../src/macros.rs)
2. **How does `#if 0 && 1/0` avoid a division error?** The condition evaluator carries an "evaluated" flag and does not perform arithmetic on the unevaluated side of `&&`, `||` and `?:`. [condition.rs](../src/condition.rs)
3. **How do `int (*f)(void)` and `int *f(void)` get different types?** Derived operators are collected outward from the identifier, with a parenthesized declarator collected first, and applied to the base type in reverse. [declarator.rs](../src/parser/declarator.rs)
4. **Who inserts the usual arithmetic conversions?** The parser, when it builds each binary, assignment, conditional and call node; the code generators only see explicit casts. [ast.rs](../src/ast.rs)
5. **How are plain `char` and `signed char` kept distinct when they have the same range?** `Integer` carries a `plain_char` flag that takes part in type identity but not in arithmetic. [integer.rs](../src/integer.rs)
6. **What decides whether `long` is 4 or 8 bytes?** The active target, consulted by `Integer::size` and by the predefined macros, set by the driver before preprocessing. [target.rs](../src/target.rs), [preprocess.rs](../src/preprocess.rs)
7. **How does `__builtin_mul_overflow` get the exact answer for 64-bit operands?** Each operand becomes a two-limb 128-bit value; the magnitudes are multiplied from 32-bit halves, the sign is restored, and overflow means truncating to the result type and extending back does not reproduce both limbs. [builtins.rs](../src/parser/builtins.rs)
8. **What stops a variable length array in a loop from exhausting the stack?** Each declaration saves the stack pointer the first time it runs and restores it on every later run, and forgets the saved positions of arrays declared after it. [parser.rs](../src/parser.rs) (`finish_vla_saves`)
9. **What does `inline` without `extern` mean here?** In C99 mode an inline-only definition is emitted with internal linkage unless the unit also declares the function without `inline` or with `extern`; with `-fgnu89-inline`, an `extern inline` body is discarded. [parser.rs](../src/parser.rs)
10. **Which locals become SSA values?** Integer, pointer, `float` and `double` locals and parameters that are not volatile and whose address is never taken anywhere in the function. [ssa.rs](../src/ssa.rs) (`Ssa::build`)
11. **How can opaque code read a local that lives in a register?** The builder lists the promoted locals the expression reads; their current values are stored to their frame slots before it runs, and the ones it assigns, including through `va_arg`, are reloaded after. [ssa.rs](../src/ssa.rs) (`opaque`)
12. **Why are `setjmp` callers excluded from SSA?** A second return from `setjmp` resumes code whose stack slots may since have been reused for other values; the allocator cannot see that edge. [ssa.rs](../src/ssa.rs) (`RETURNS_TWICE`)
13. **Which backedge value does a loop phi read?** The phi is created empty when the loop head is read, and filled after all blocks exist by reading the local at the end of each predecessor, including the backedge. [ssa.rs](../src/ssa.rs)
14. **When does a branch on a constant remove a phi operand?** Constant propagation marks only the taken edge executable; phi evaluation and copy propagation ignore operands from non-executable edges. [analysis.rs](../src/ssa/analysis.rs)
15. **Why can't value numbering reuse a computation from a sibling branch?** It walks the dominator tree and drops a block's entries when leaving it, so only dominating definitions are available. [numbering.rs](../src/ssa/numbering.rs)
16. **Why are loads never reused?** A store or opaque code between two loads can change memory, and the IR has no alias analysis to prove otherwise. [numbering.rs](../src/ssa/numbering.rs)
17. **How does the allocator know a value must survive a call?** Calls and opaque code are clobber positions; an interval that strictly contains one may only use callee-saved registers or the stack. [allocation.rs](../src/ssa/allocation.rs)
18. **What was the miscompile fuzzing found, and what guards it now?** Stack slots were handed out at eviction time, so an evicted value could share a slot with a value that used it earlier in the same interval. Slots are now assigned in a second scan, and a unit test checks that overlapping intervals never share a location. [allocation.rs](../src/ssa/allocation.rs)
19. **What happens when two phi copies swap registers?** Copies whose destination no other copy reads go first; what remains are cycles, whose sources are pushed and then popped into the destinations. [x86/ssa.rs](../src/x86/ssa.rs)
20. **How is a record ABI tested when the same mistake on both sides would cancel out?** The ABI runner builds caller and callee separately and links each with a GCC-compiled other half. [programs.py](../scripts/programs.py), [tests/abi](../tests/abi)
21. **How does a C `goto` into a loop work in Wasm?** Every block is a case of a dispatch loop on a program counter, so any block can follow any other. [wasm/function.rs](../src/wasm/function.rs), [flow.rs](../src/flow.rs)
22. **Which GCC torture tests count against the score?** All of them; a test whose directives the harness cannot evaluate, or that requires a feature this target lacks, counts as not passed and is listed with the reason. Selectors for other targets are evaluated, not skipped. [torture.py](../scripts/torture.py), [suites.py](../scripts/suites.py)
23. **How is a miscompile told apart from undefined behaviour in a fuzzed program?** A program counts only when GCC at -O0 and -O2 and Clang at -O2 print the same checksum; disagreement among them is recorded separately and never counted as a mismatch. [fuzz.py](../scripts/fuzz.py), [differential.py](../scripts/differential.py)
24. **How do you know an optimization did not change a benchmark's result?** Every timed run's output is hashed and must equal the GCC -O0 output; zlib output is also decompressed and compared byte for byte. [benchmarks.py](../scripts/benchmarks.py)
25. **How would you notice a playground that sends source to a server?** The browser test records network requests while compiling and running C, Lua and SQLite, alongside a case that must fail to compile. [browser.py](../scripts/browser.py)
