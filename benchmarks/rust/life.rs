// Port of benchmarks/flux/life.flx: the Game of Life on a 48 x 48 board kept
// as a linked list of rows, each a linked list of 0s and 1s.
use std::env;
use std::rc::Rc;

struct Node<T> {
    head: T,
    tail: List<T>,
}
type List<T> = Option<Rc<Node<T>>>;
type Row = List<i64>;

fn cons<T>(head: T, tail: List<T>) -> List<T> {
    Some(Rc::new(Node { head, tail }))
}

fn zeros(n: i64) -> Row {
    if n == 0 { None } else { cons(0, zeros(n - 1)) }
}

// Each cell plus its left and right neighbours.
fn row_sums(row: &Row, left: i64) -> Row {
    match row {
        None => None,
        Some(n) => match &n.tail {
            None => cons(left + n.head, None),
            Some(r) => cons(left + n.head + r.head, row_sums(&n.tail, n.head)),
        },
    }
}

fn add3(a: &Row, b: &Row, c: &Row) -> Row {
    match (a, b, c) {
        (Some(x), Some(y), Some(z)) => {
            cons(x.head + y.head + z.head, add3(&x.tail, &y.tail, &z.tail))
        }
        _ => None,
    }
}

// The next row from the 3 x 3 sums, which include the cell itself.
fn rule(sums: &Row, row: &Row) -> Row {
    match (sums, row) {
        (Some(s), Some(c)) => {
            let alive = if s.head == 3 || (c.head == 1 && s.head == 4) { 1 } else { 0 };
            cons(alive, rule(&s.tail, &c.tail))
        }
        _ => None,
    }
}

fn step_rows(above: &Row, rows: &List<Row>, blank: &Row) -> List<Row> {
    match rows {
        None => None,
        Some(n) => cons(
            step_row(above, &n.head, first_or(&n.tail, blank)),
            step_rows(&n.head, &n.tail, blank),
        ),
    }
}

fn first_or<'a>(rows: &'a List<Row>, blank: &'a Row) -> &'a Row {
    match rows {
        Some(n) => &n.head,
        None => blank,
    }
}

fn step_row(above: &Row, row: &Row, below: &Row) -> Row {
    rule(&add3(&row_sums(above, 0), &row_sums(row, 0), &row_sums(below, 0)), row)
}

fn generations(mut board: List<Row>, n: i64, blank: &Row) -> List<Row> {
    for _ in 0..n {
        board = step_rows(blank, &board, blank);
    }
    board
}

fn count_row(mut row: &Row, mut acc: i64) -> i64 {
    while let Some(n) = row {
        acc += n.head;
        row = &n.tail;
    }
    acc
}

fn population(mut board: &List<Row>, mut acc: i64) -> i64 {
    while let Some(n) = board {
        acc = count_row(&n.head, acc);
        board = &n.tail;
    }
    acc
}

// A row of width cells with the given columns alive; cols is sorted.
fn make_row(col: i64, width: i64, cols: &Row) -> Row {
    if col == width {
        None
    } else {
        match cols {
            Some(c) if c.head == col => cons(1, make_row(col + 1, width, &c.tail)),
            _ => cons(0, make_row(col + 1, width, cols)),
        }
    }
}

// The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
fn start_row(r: i64, width: i64) -> Row {
    if r == 22 {
        make_row(0, width, &cons(23, cons(24, None)))
    } else if r == 23 {
        make_row(0, width, &cons(22, cons(23, None)))
    } else if r == 24 {
        make_row(0, width, &cons(23, None))
    } else {
        zeros(width)
    }
}

fn start(r: i64, size: i64) -> List<Row> {
    if r == size { None } else { cons(start_row(r, size), start(r + 1, size)) }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(100);
    let width = 48;
    println!("{}", population(&generations(start(0, width), n, &zeros(width)), 0));
}
