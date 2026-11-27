use super::*;

// The buffer holds the owning frame, dispatcher PC, C stack, call site and
// int result. Each live invocation with a saved continuation needs a distinct BP.
impl Body<'_> {
    fn jump_tag(&mut self) {
        self.module.jump_tag = Some(self.module.type_id(Abi {
            params: vec![I32],
            result: None,
        }));
    }

    pub(super) fn save_jump(&mut self, buf: &Expr) -> Result<(), String> {
        self.jump_tag();
        let (pending, value) = match self.jump_state {
            Some(state) => state,
            None => {
                self.reserve(4, 4)?;
                let state = (self.local(I32), self.local(I32));
                self.jump_state = Some(state);
                state
            }
        };
        self.jump_sites += 1;
        let site = self.jump_sites;
        self.get(pending);
        self.i32(site);
        self.code.extend([0x46, 0x04, I64]);
        self.i32(0);
        self.set(pending);
        self.get(value);
        self.code.extend([0xac, 0x05]);
        self.expr(buf)?;
        self.code.push(0xa7);
        let pointer = self.save(I32);
        for (offset, local) in [(0, self.bp), (4, self.pc)] {
            self.get(pointer);
            self.get(local);
            self.mem(0x36, offset);
        }
        self.get(pointer);
        self.index(0x23, 0);
        self.mem(0x36, 8);
        self.get(pointer);
        self.i32(site);
        self.mem(0x36, 12);
        self.i64(0);
        self.code.push(0x0b);
        Ok(())
    }

    pub(super) fn restore_jump(&mut self, buf: &Expr, val: &Expr) -> Result<(), String> {
        self.jump_tag();
        self.expr(buf)?;
        self.code.push(0xa7);
        let pointer = self.save(I32);
        self.expr(val)?;
        self.code.push(0xa7);
        let value = self.save(I32);
        self.get(pointer);
        self.get(value);
        self.i32(1);
        self.get(value);
        self.code.push(0x1b);
        self.mem(0x36, 16);
        self.get(pointer);
        self.index(0x08, 0);
        self.i64(0);
        Ok(())
    }

    pub(super) fn catching_dispatch(&mut self, dispatch: Vec<u8>) {
        let (pending, value) = self.jump_state.unwrap();
        // A catch transfers the thrown i32 to the enclosing block's result.
        self.code.extend([0x02, I32, 0x1f, 0x40, 1, 0, 0, 0]);
        self.code.extend(dispatch);
        self.code.extend([0x0c, 2, 0x0b, 0x00, 0x0b]);
        let pointer = self.save(I32);
        self.get(pointer);
        self.mem(0x28, 0);
        self.get(self.bp);
        self.code.extend([0x47, 0x04, 0x40]);
        self.get(pointer);
        self.index(0x08, 0);
        self.code.push(0x0b);
        for (offset, local) in [(4, self.pc), (12, pending), (16, value)] {
            self.get(pointer);
            self.mem(0x28, offset);
            self.set(local);
        }
        self.get(pointer);
        self.mem(0x28, 8);
        self.index(0x24, 0);
    }
}
