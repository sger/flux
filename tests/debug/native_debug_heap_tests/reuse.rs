use super::*;

const FORWARDED_CHILD: &str = r"type Pair2<T> = Pair2(T, T)

fn numbers(n) {
    [n, n + 1, n + 2]
}

fn forwarded_child(xs, acc) {
    match xs {
        [y | ys] -> Pair2([y | acc], ys),
        _ -> Pair2(xs, acc),
    }
}

fn lengths(p) {
    match p {
        Pair2(a, b) -> len(a) + len(b),
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let p = forwarded_child(numbers(n), [n])
        count(n - 1, total + lengths(p))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

const GROW_OTHER_SHAPE: &str = r"type Shape = Circle(Int) | Square(Int)

fn make(n) {
    if n % 2 == 0 { Circle(n) } else { Square(n) }
}

fn grow(s) {
    match s {
        Circle(r) -> Circle(r + 1),
        _ -> Circle(0),
    }
}

fn size(s) {
    match s {
        Circle(r) -> r,
        Square(w) -> w,
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let s = grow(make(n))
        count(n - 1, total + size(s))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

const WALK_GIVES_ITS_LIST_AWAY: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn keep(token, v) {
    if len(token) < 0 { match [token] { _ -> v } } else { v }
}

fn walk(xs) {
    match xs {
        [h | t] -> [keep(xs, h) | walk(t)],
        _ -> [],
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = walk(numbers(n))
        count(n - 1, total + len(ys))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

/// KI-121: a value given away or reused on one path is released on the
/// others: the arm that does not rebuild a circle releases the square it
/// matched, and the arm that gives the list a copy releases the list after
/// its last read.
#[test]
fn a_value_moved_on_one_path_is_released_on_the_others() {
    let scratch = Scratch::new("debug-heap-moved-on-one-path");
    let failures: Vec<String> = [
        ("grow_other_shape", GROW_OTHER_SHAPE),
        ("walk_gives_its_list_away", WALK_GIVES_ITS_LIST_AWAY),
    ]
    .into_iter()
    .filter_map(|(name, program)| {
        let (_, _, live) = per_thousand_cells(&scratch, name, program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const READ_OR_DEAD: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn turn(n, keep) {
    let xs = numbers(n)
    if keep { len(xs) } else { 0 }
}

fn count(n, total) {
    if n == 0 { total } else {
        count(n - 1, total + turn(n, n % 2 == 0))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

const GIVEN_OR_READ_IN_A_LET: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn bump(xs) {
    match xs {
        [h | t] -> [h + 1 | t],
        _ -> xs,
    }
}

fn turn(n, give) {
    let xs = numbers(n)
    let a = if give { len(bump(xs)) } else { len(xs) }
    a + 1
}

fn count(n, total) {
    if n == 0 { total } else {
        count(n - 1, total + turn(n, n % 2 == 0))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

const GIVEN_OR_READ_IN_A_MATCHED_VALUE: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn bump(xs) {
    match xs {
        [h | t] -> [h + 1 | t],
        _ -> xs,
    }
}

fn show(n, k) {
    len(numbers(n)) + k * 3
}

fn turn(n, give) {
    let xs = numbers(n)
    match (if give { len(bump(xs)) } else { len(xs) }) {
        1 -> show(n, 1) + show(n, 2) * show(n, 3) + show(n, 4) * show(n, 5),
        2 -> show(n, 6) + show(n, 7) * show(n, 8) + show(n, 9) * show(n, 10),
        3 -> show(n, 11) + show(n, 12) * show(n, 13) + show(n, 14) * show(n, 15),
        _ -> show(n, 16) + show(n, 17) * show(n, 18) + show(n, 19) * show(n, 20),
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        count(n - 1, total + turn(n, n % 2 == 0))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

/// A list read in one branch and dead in the other is released on both. So is
/// one that a branch inside a binding gives away and the other branch only
/// reads: the code after the binding never sees the list, so the release has
/// to be in the branch that reads it.
#[test]
fn a_value_given_away_or_read_inside_a_binding_is_released_ki121() {
    let scratch = Scratch::new("debug-heap-given-or-read-ki121");
    let failures: Vec<String> = [
        ("read_or_dead", READ_OR_DEAD),
        ("given_or_read_in_a_let", GIVEN_OR_READ_IN_A_LET),
        ("given_or_read_in_a_matched_value", GIVEN_OR_READ_IN_A_MATCHED_VALUE),
    ]
    .into_iter()
    .filter_map(|(name, program)| {
        let (_, _, live) = per_thousand_cells(&scratch, name, program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const LENS_OF_ROWS: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn rows(n) {
    [numbers(n), numbers(n + 1)]
}

fn lens(xss) {
    match xss {
        [xs | rest] -> [len(xs) | lens(rest)],
        _ -> [],
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = lens(rows(n))
        count(n - 1, total + len(ys))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

/// KI-121: a field the arm copies before releasing its cell, and then only
/// reads, is released after that read. Each row is read once and left
/// behind, while the rebuild still reuses the outer list's cells: 8 blocks
/// a turn, all freed.
#[test]
fn a_field_only_read_after_its_cell_is_released_is_released_too() {
    let scratch = Scratch::new("debug-heap-field-only-read");
    let (allocs, _, live) = per_thousand_cells(&scratch, "lens_of_rows", LENS_OF_ROWS);
    assert_eq!((allocs, live), (8000, 0), "(allocs, live) per 1000 turns");
}

const RBTREE_INSERTS: &str = r"type Color = Red | Black
type Tree = Leaf | Node(Color, Tree, Int, Bool, Tree)

fn count_true(tree: Tree) -> Int {
    match tree {
        Leaf -> 0,
        Node(_, left, _, value, right) ->
            count_true(left) + (if value { 1 } else { 0 }) + count_true(right),
    }
}

fn is_red(tree: Tree) -> Bool {
    match tree {
        Node(Red, _, _, _, _) -> true,
        _ -> false,
    }
}

fn balance1(left_tree: Tree, right_tree: Tree) -> Tree {
    match left_tree {
        Node(_, _, kv, vv, tail) -> match right_tree {
            Node(_, Node(Red, l, kx, vx, r1), ky, vy, r2) ->
                Node(Red, Node(Black, l, kx, vx, r1), ky, vy, Node(Black, r2, kv, vv, tail)),
            Node(_, l1, ky, vy, Node(Red, l2, kx, vx, r)) ->
                Node(Red, Node(Black, l1, ky, vy, l2), kx, vx, Node(Black, r, kv, vv, tail)),
            Node(_, l, ky, vy, r) ->
                Node(Black, Node(Red, l, ky, vy, r), kv, vv, tail),
            _ -> Leaf,
        },
        _ -> Leaf,
    }
}

fn balance2(left_tree: Tree, right_tree: Tree) -> Tree {
    match left_tree {
        Node(_, tree0, kv, vv, _) -> match right_tree {
            Node(_, Node(Red, l, kx1, vx1, r1), ky, vy, r2) ->
                Node(Red, Node(Black, tree0, kv, vv, l), kx1, vx1, Node(Black, r1, ky, vy, r2)),
            Node(_, l1, ky, vy, Node(Red, l2, kx2, vx2, r2)) ->
                Node(Red, Node(Black, tree0, kv, vv, l1), ky, vy, Node(Black, l2, kx2, vx2, r2)),
            Node(_, l, ky, vy, r) ->
                Node(Black, tree0, kv, vv, Node(Red, l, ky, vy, r)),
            _ -> Leaf,
        },
        _ -> Leaf,
    }
}

fn ins(tree: Tree, kx: Int, vx: Bool) -> Tree {
    match tree {
        Leaf -> Node(Red, Leaf, kx, vx, Leaf),
        Node(Red, a, ky, vy, b) ->
            if kx < ky {
                Node(Red, ins(a, kx, vx), ky, vy, b)
            } else if ky < kx {
                Node(Red, a, ky, vy, ins(b, kx, vx))
            } else {
                Node(Red, a, kx, vx, b)
            },
        Node(Black, a, ky, vy, b) ->
            if kx < ky {
                if is_red(a) {
                    balance1(Node(Black, Leaf, ky, vy, b), ins(a, kx, vx))
                } else {
                    Node(Black, ins(a, kx, vx), ky, vy, b)
                }
            } else if ky < kx {
                if is_red(b) {
                    balance2(Node(Black, a, ky, vy, Leaf), ins(b, kx, vx))
                } else {
                    Node(Black, a, ky, vy, ins(b, kx, vx))
                }
            } else {
                Node(Black, a, kx, vx, b)
            },
    }
}

fn set_black(tree: Tree) -> Tree {
    match tree {
        Node(_, left, key, value, right) -> Node(Black, left, key, value, right),
        other -> other,
    }
}

fn insert(tree: Tree, key: Int, value: Bool) -> Tree {
    if is_red(tree) {
        set_black(ins(tree, key, value))
    } else {
        ins(tree, key, value)
    }
}

fn mk_map_aux(n: Int, tree: Tree) -> Tree {
    if n == 0 {
        tree
    } else {
        let n1 = n - 1
        let next = insert(tree, n1, n1 % 10 == 0)
        mk_map_aux(n1, next)
    }
}

fn main() {
    print(count_true(mk_map_aux(SIZE, Leaf)))
}
";

/// KI-257: `ins` matches `Node(Red, a, ky, vy, b)`. When the node is unique
/// its arm takes the cell at the match and hands `a` and `b` over without a
/// copy, so the child stays unique in the recursive call and the whole path
/// is rebuilt in place. Allocations per insert then don't grow with the
/// tree's depth.
#[test]
fn an_rbtree_insert_allocates_the_same_per_key_at_any_depth() {
    let scratch = Scratch::new("debug-heap-rbtree-inserts");
    let (allocs, _, live) = per_thousand_cells(&scratch, "rbtree_inserts", RBTREE_INSERTS);
    assert_eq!((allocs, live), (2998, 0), "(allocs, live) per 1000 more keys");
}

// nbody (`benchmarks/flux/nbody.flx`), run for SIZE steps.
const NBODY_STEPS: &str = r"type Body = Body(Float, Float, Float, Float, Float, Float, Float)

type Bodies = BNil | BCons(Body, Bodies)

fn solar_mass() -> Float {
    4.0 * 3.141592653589793 * 3.141592653589793
}

fn planet(x: Float, y: Float, z: Float, vx: Float, vy: Float, vz: Float, mass: Float) -> Body {
    Body(x, y, z, vx * 365.24, vy * 365.24, vz * 365.24, mass * solar_mass())
}

fn initial() -> Bodies {
    let sun = Body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, solar_mass())
    let jupiter = planet(
        4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
        1.66007664274403694e-03, 7.69901118419740425e-03, -6.90460016972063023e-05,
        9.54791938424326609e-04)
    let saturn = planet(
        8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
        -2.76742510726862411e-03, 4.99852801234917238e-03, 2.30417297573763929e-05,
        2.85885980666130812e-04)
    let uranus = planet(
        1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
        2.96460137564761618e-03, 2.37847173959480950e-03, -2.96589568540237556e-05,
        4.36624404335156298e-05)
    let neptune = planet(
        1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
        2.68067772490389322e-03, 1.62824170038242295e-03, -9.51592254519715870e-05,
        5.15138902046611451e-05)
    BCons(sun, BCons(jupiter, BCons(saturn, BCons(uranus, BCons(neptune, BNil)))))
}

// Returns the total momentum in the velocity fields of a massless body.
fn momentum(bs: Bodies, px: Float, py: Float, pz: Float) -> Body {
    match bs {
        BNil -> Body(0.0, 0.0, 0.0, px, py, pz, 0.0),
        BCons(b, rest) -> match b {
            Body(_, _, _, vx, vy, vz, m) -> momentum(rest, px + vx * m, py + vy * m, pz + vz * m),
        },
    }
}

// Gives the sun the opposite of the total momentum, so the system as a whole
// stays at rest.
fn offset_momentum(bs: Bodies) -> Bodies {
    match momentum(bs, 0.0, 0.0, 0.0) {
        Body(_, _, _, px, py, pz, _) -> match bs {
            BCons(sun, planets) -> match sun {
                Body(x, y, z, _, _, _, m) ->
                    BCons(Body(x, y, z, -px / solar_mass(), -py / solar_mass(), -pz / solar_mass(), m), planets),
            },
            BNil -> BNil,
        },
    }
}

fn potential(m: Float, om: Float, dx: Float, dy: Float, dz: Float) -> Float {
    (m * om) / sqrt(dx * dx + dy * dy + dz * dz)
}

fn pair_energy(b: Body, rest: Bodies, e: Float) -> Float {
    match rest {
        BNil -> e,
        BCons(o, more) -> match b {
            Body(x, y, z, _, _, _, m) -> match o {
                Body(ox, oy, oz, _, _, _, om) -> pair_energy(b, more, e - potential(m, om, x - ox, y - oy, z - oz)),
            },
        },
    }
}

fn energy_from(bs: Bodies, e: Float) -> Float {
    match bs {
        BNil -> e,
        BCons(b, rest) -> match b {
            Body(_, _, _, vx, vy, vz, m) ->
                energy_from(rest, pair_energy(b, rest, e + 0.5 * m * (vx * vx + vy * vy + vz * vz))),
        },
    }
}

fn energy(bs: Bodies) -> Float {
    energy_from(bs, 0.0)
}

fn magnitude(dx: Float, dy: Float, dz: Float) -> Float {
    let d2 = dx * dx + dy * dy + dz * dz
    0.01 / (d2 * sqrt(d2))
}

fn pull(b: Body, i: Int, rest: Bodies, j: Int, vx: Float, vy: Float, vz: Float, om: Float, dx: Float, dy: Float, dz: Float) -> Body {
    let mag = magnitude(dx, dy, dz)
    kick(b, i, rest, j + 1, vx - dx * om * mag, vy - dy * om * mag, vz - dz * om * mag)
}

// Pulls body `i` towards every other body, in index order, then moves it.
// Visiting the others in index order gives the same rounding as the usual
// loop over pairs, so the mutable ports print the same energies.
fn kick(b: Body, i: Int, others: Bodies, j: Int, vx: Float, vy: Float, vz: Float) -> Body {
    match others {
        BNil -> match b {
            Body(x, y, z, _, _, _, m) -> Body(x + 0.01 * vx, y + 0.01 * vy, z + 0.01 * vz, vx, vy, vz, m),
        },
        BCons(o, rest) -> if j == i {
            kick(b, i, rest, j + 1, vx, vy, vz)
        } else {
            match b {
                Body(x, y, z, _, _, _, _) -> match o {
                    Body(ox, oy, oz, _, _, _, om) -> pull(b, i, rest, j, vx, vy, vz, om, x - ox, y - oy, z - oz),
                },
            }
        },
    }
}

fn advance_from(all: Bodies, bs: Bodies, i: Int) -> Bodies {
    match bs {
        BNil -> BNil,
        BCons(b, rest) -> match b {
            Body(_, _, _, vx, vy, vz, _) -> BCons(kick(b, i, all, 0, vx, vy, vz), advance_from(all, rest, i + 1)),
        },
    }
}

fn run(bs: Bodies, n: Int) -> Bodies {
    if n == 0 { bs } else { run(advance_from(bs, bs, 0), n - 1) }
}

fn main() {
    let bs = offset_momentum(initial())
    print(round(energy(run(bs, SIZE)) * 1.0e9))
}
";

/// Proposal 0210: nbody's Floats are raw in bodies, worker positions and
/// `Body`'s fields, so a step allocates only the cells it keeps: five new
/// bodies and five list cells. Every Float operation boxed its result
/// before (440 a step), and with raw bodies alone each new body's six new
/// fields were boxed (40 a step).
#[test]
fn an_nbody_step_allocates_only_the_bodies_it_builds() {
    let scratch = Scratch::new("debug-heap-nbody-steps");
    let (allocs, _, live) = per_thousand_cells(&scratch, "nbody_steps", NBODY_STEPS);
    assert_eq!((allocs, live), (10_000, 0), "(allocs, live) per 1000 more steps");
}

const ARRAY_TO_LIST: &str = r"fn to_list(arr, idx) {
    if idx >= len(arr) { [] } else {
        match arr[idx] {
            Some(v) -> [v | to_list(arr, idx + 1)],
            _ -> to_list(arr, idx + 1)
        }
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = to_list([|n, n + 1, n + 2|], 0)
        count(n - 1, total + len(ys))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

/// KI-121: the option an index returns is matched and its value moved into
/// a new cell; nothing reuses the option, so it is released, whether the
/// cell is built before or after that release.
#[test]
fn an_option_matched_and_not_reused_is_released() {
    let scratch = Scratch::new("debug-heap-array-to-list");
    let (allocs, _, live) = per_thousand_cells(&scratch, "array_to_list", ARRAY_TO_LIST);
    assert_eq!(live, 0, "live per 1000 turns ({allocs} allocs)");
}

const BRANCH_REBUILD: &str = r"fn cell(n) { Some(None) }
fn read(opt) { match opt { Some(_) -> 1, _ -> 0 } }

fn rebuild(opt, keep) {
    match opt {
        Some(v) -> if keep { Some(v) } else { None },
        _ -> None
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let xs = cell(n)
        let ys = rebuild(xs, n % 2 == 0)
        let next = total + read(ys) + EXTRA_READ
        count(n - 1, next)
    }
}

fn main() { print(count(SIZE, 0)) }
";

// A nullary payload isolates shell accounting from extra copies of heap fields.
// The later read retains a second reference to the same cell across rebuild.
#[test]
fn a_matched_cell_reused_on_only_one_path_is_released() {
    let scratch = Scratch::new("debug-heap-branch-rebuild");
    for (name, extra_read) in [("unique", "0"), ("shared", "read(xs)")] {
        let program = BRANCH_REBUILD.replace("EXTRA_READ", extra_read);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        assert_eq!(live, 0, "{name}: live per 1000 turns");
    }
}

const MERGE: &str = r"fn merge(left, right) {
    match left {
        [a | at] -> match right {
            [b | bt] -> if a <= b { [a | merge(at, right)] } else { [b | merge(left, bt)] },
            _ -> left
        },
        _ -> right
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = merge([n, n + 2, n + 4], [n + 1, n + 3, n + 5])
        count(n - 1, total + len(ys))
    }
}

fn main() { print(count(SIZE, 0)) }
";

/// KI-121: each arm keeps the other list whole and rebuilds in its own cell.
/// The tail it passes on is copied once, before that cell may be released;
/// a second copy where it is passed is a reference nothing gives back.
#[test]
fn a_merge_that_rebuilds_in_its_own_cells_copies_each_field_once() {
    let scratch = Scratch::new("debug-heap-merge");
    let (allocs, _, live) = per_thousand_cells(&scratch, "merge", MERGE);
    assert_eq!(live, 0, "live per 1000 turns ({allocs} allocs)");
}

/// A cons rebuilt in the cell of the list it was matched from, inside a
/// fresh wrapper, is built once. A second, unused copy of it was left
/// behind each turn, holding its fields with references it never had.
#[test]
fn a_forwarded_child_leaves_no_cell_behind() {
    let scratch = Scratch::new("debug-heap-forwarded-child");
    let (_, _, live) = per_thousand_cells(&scratch, "forwarded_child", FORWARDED_CHILD);
    assert_eq!(live, 0, "blocks left live per 1000 turns");
}

const ZEROS_OF_ROWS: &str = r"fn rows(n) {
    [[n], [n + 1], [n + 2]]
}

fn zeros(xss) {
    match xss {
        [_ | rest] -> [0 | zeros(rest)],
        _ -> []
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = zeros(rows(n))
        count(n - 1, total + len(ys))
    }
}

fn main() { print(count(SIZE, 0)) }
";

const KEEP_LEFT: &str = r"type Pair2<T> = Pair2(T, T)

fn make(n) { Pair2([n], [n + 1]) }

fn keep_left(p) {
    match p {
        Pair2(a, _) -> Pair2(a, []),
    }
}

fn size(p) { match p { Pair2(a, b) -> len(a) + len(b) } }

fn count(n, total) {
    if n == 0 { total } else {
        let p = keep_left(make(n))
        count(n - 1, total + size(p))
    }
}

fn main() { print(count(SIZE, 0)) }
";

const RESET_OPTION: &str = r"fn make(n) { Some([n]) }

fn reset(o) {
    match o {
        Some(_) -> Some([0]),
        _ -> None
    }
}

fn size(o) { match o { Some(xs) -> len(xs), _ -> 0 } }

fn count(n, total) {
    if n == 0 { total } else {
        let o = reset(make(n))
        count(n - 1, total + size(o))
    }
}

fn main() { print(count(SIZE, 0)) }
";

const SUM_PAIRS: &str = r"fn numbers(n) {
    [n, n + 1, n + 2, n + 3]
}

fn pairs(xs) {
    match xs {
        [a | [b | t]] -> [a + b | pairs(t)],
        _ -> []
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let ys = pairs(numbers(n))
        count(n - 1, total + len(ys))
    }
}

fn main() { print(count(SIZE, 0)) }
";

/// A cell rebuilt in place holds new fields, so each old field nothing took
/// over is released first: a wildcard, an unused binder, an inner cell. The
/// first three split into unique and shared paths; the last two reuse the
/// cell where its plain release was.
#[test]
fn a_reused_cell_releases_the_fields_it_does_not_keep() {
    let scratch = Scratch::new("debug-heap-reused-cell-fields");
    let failures: Vec<String> = [
        ("wildcard", ZEROS_OF_ROWS.to_string()),
        ("unused", ZEROS_OF_ROWS.replace("[_ | rest]", "[xs | rest]")),
        ("constructor", KEEP_LEFT.to_string()),
        ("plain", RESET_OPTION.to_string()),
        ("inner_cell", SUM_PAIRS.to_string()),
    ]
    .into_iter()
    .filter_map(|(name, program)| {
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const RETURN_A_COUNT: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn pick(n) {
    let xs = numbers(n)
    let ys = numbers(n + 1)
    if n > 0 { return len(xs) }
    len(ys)
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + pick(n)) }
}

fn main() { print(count(SIZE, 0)) }
";

const RETURN_A_LIST: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn pick(n) {
    let xs = numbers(n)
    let ys = numbers(n + 1)
    if n > 0 { return xs }
    ys
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + len(pick(n))) }
}

fn main() { print(count(SIZE, 0)) }
";

const RETURN_PAST_A_PARAMETER: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn pick(xs, n) {
    if n > 0 { return [n] }
    xs
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + len(pick(numbers(n), n))) }
}

fn main() { print(count(SIZE, 0)) }
";

const RETURN_A_FIELD: &str = r"fn numbers(n) {
    [n, n + 1, n + 2]
}

fn pick(n) {
    let rows = [numbers(n), numbers(n + 1)]
    match rows {
        [r | _] -> if len(r) > 0 { return r },
        _ -> if n < 0 { return numbers(0) }
    }
    numbers(0)
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + len(pick(n))) }
}

fn main() { print(count(SIZE, 0)) }
";

/// An early return leaves the function with the values it holds still to
/// release: those it never gives away go before it does, and a field it
/// returns is copied out of its list first.
#[test]
fn an_early_return_releases_what_the_function_holds() {
    let scratch = Scratch::new("debug-heap-early-return");
    let failures: Vec<String> = [
        ("count", RETURN_A_COUNT),
        ("list", RETURN_A_LIST),
        ("parameter", RETURN_PAST_A_PARAMETER),
        ("field", RETURN_A_FIELD),
    ]
    .into_iter()
    .filter_map(|(name, program)| {
        let (_, _, live) = per_thousand_cells(&scratch, name, program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const LEND_A_FUNCTION: &str = r"fn double(x) { x * 2 }

fn apply(f, x) { f(x) }

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + apply(double, n)) }
}

fn main() { print(count(SIZE, 0)) }
";

const LEND_A_LITERAL: &str = r#"fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + len("hello")) }
}

fn main() { print(count(SIZE, 0)) }
"#;

const RETURN_A_LITERAL: &str = r#"fn tag(n) {
    if n % 2 == 0 { "even" } else { "odd" }
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + len(tag(n))) }
}

fn main() { print(count(SIZE, 0)) }
"#;

/// A top-level function used as a value and a string literal are the same
/// value every time, so each is made once, outside the heap, and never
/// released: no use allocates, and a use that only lends one leaves nothing
/// behind.
#[test]
fn a_function_or_literal_used_as_a_value_is_never_allocated() {
    let scratch = Scratch::new("debug-heap-static-values");
    let failures: Vec<String> = [
        ("lent_function", LEND_A_FUNCTION),
        ("lent_literal", LEND_A_LITERAL),
        ("returned_literal", RETURN_A_LITERAL),
    ]
    .into_iter()
    .filter_map(|(name, program)| {
        let (allocs, _, live) = per_thousand_cells(&scratch, name, program);
        (allocs != 0 || live != 0).then(|| {
            format!("{name}: {allocs} blocks allocated and {live} left live per 1000 turns")
        })
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const NODES_OF_TREES: &str = r"type Tree = Node(Tree, Tree) | Tip

fn make(depth: Int) -> Tree {
    if depth <= 0 { Tip } else { Node(make(depth - 1), make(depth - 1)) }
}

// `tree` is owned: the `Tip` arm stores it.
fn nodes(tree: Tree) -> Int {
    match tree {
        Node(left, right) -> nodes(left) + nodes(right) + 1,
        Tip -> len([tree]) - 1,
    }
}

fn count(n, total) {
    if n == 0 { total } else {
        let tree = make(4)
        KEEP
        count(n - 1, total + nodes(tree) + len(kept))
    }
}

fn main() {
    print(count(SIZE, 0))
}
";

/// KI-164: `nodes`'s `Node` arm builds no cell, so on the unique path it
/// frees each cell alone and hands both children on. Every node and leaf of
/// a tree is still freed exactly once: 31 a turn, none left live, whether
/// the tree is the walk's alone or also kept in a list (one block more),
/// where the walk takes the shared path at every level and the list frees
/// the tree afterwards.
#[test]
fn a_walk_that_frees_each_cell_as_it_reads_it_frees_every_cell() {
    let scratch = Scratch::new("debug-heap-nodes-of-trees");
    for (name, keep) in [("alone", "let kept = []"), ("kept", "let kept = [tree]")] {
        let program = NODES_OF_TREES.replace("KEEP", keep);
        let (allocs, frees, live) = per_thousand_cells(&scratch, name, &program);
        let expected_allocs = if name == "kept" { 32_000 } else { 31_000 };
        assert_eq!((allocs, frees, live), (expected_allocs, expected_allocs, 0), "{name}");

        let path = scratch.write(&format!("nodes_{name}.flx"), &program.replace("SIZE", "50"));
        let file = path.to_string_lossy();
        let (vm, vm_err, vm_code) = run(&scratch, &file, &[], None);
        assert_eq!(vm_code, 0, "{name} on the VM:\n{vm_err}");
        let (native, native_err, native_code) =
            run(&scratch, &file, &["--native", "--debug-heap"], None);
        assert_eq!(native_code, 0, "{name} on the debug heap:\n{native_err}");
        assert_eq!(native, vm, "{name}");
    }
}
