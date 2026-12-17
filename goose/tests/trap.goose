// A program that traps, for the check that wsxd notices a supervisor that ended on a trap
// (crates/wsx/tests/routine_wsxd_lifecycle.rs): it reads stdin as wsx-run does and then
// indexes past the end of a table.
import std;
import os;

fn main() {
    var spec: u8[>..] = [];
    read_stdin(spec);
    var table: i64[>..] = [1, 2, 3];
    let at = spec.len as i64 + 10;
    print(table[at]);
}
