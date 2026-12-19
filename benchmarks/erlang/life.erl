-module(life).
-export([main/0, main/1]).

%% Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
%% kept as a list of rows of 0s and 1s, from an R-pentomino; prints the
%% population after n generations.

main() ->
    run(100).

main([]) ->
    run(100);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Width = 48,
    io:format("~b~n", [population(generations(start(0, Width), N, zeros(Width)), 0)]).

zeros(0) -> [];
zeros(N) -> [0 | zeros(N - 1)].

%% Each cell plus its left and right neighbours.
row_sums([], _) -> [];
row_sums([C], Left) -> [Left + C];
row_sums([C | [R | _] = Rest], Left) -> [Left + C + R | row_sums(Rest, C)].

add3([X | XS], [Y | YS], [Z | ZS]) -> [X + Y + Z | add3(XS, YS, ZS)];
add3(_, _, _) -> [].

%% The next row from the 3 x 3 sums, which include the cell itself.
rule([S | SS], [C | CS]) ->
    Cell = if
        S == 3 orelse (C == 1 andalso S == 4) -> 1;
        true -> 0
    end,
    [Cell | rule(SS, CS)];
rule(_, _) -> [].

step_rows(_, [], _) -> [];
step_rows(Above, [Row | Rest], Blank) ->
    [step_row(Above, Row, first_or(Rest, Blank)) | step_rows(Row, Rest, Blank)].

first_or([Next | _], _) -> Next;
first_or(_, Blank) -> Blank.

step_row(Above, Row, Below) ->
    rule(add3(row_sums(Above, 0), row_sums(Row, 0), row_sums(Below, 0)), Row).

generations(Board, 0, _) -> Board;
generations(Board, N, Blank) -> generations(step_rows(Blank, Board, Blank), N - 1, Blank).

count_row([], Acc) -> Acc;
count_row([C | CS], Acc) -> count_row(CS, Acc + C).

population([], Acc) -> Acc;
population([Row | Rest], Acc) -> population(Rest, count_row(Row, Acc)).

%% A row of Width cells with the given columns alive; Cols is sorted.
make_row(Width, Width, _) -> [];
make_row(Col, Width, [Col | CS]) -> [1 | make_row(Col + 1, Width, CS)];
make_row(Col, Width, Cols) -> [0 | make_row(Col + 1, Width, Cols)].

%% The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
start_row(22, Width) -> make_row(0, Width, [23, 24]);
start_row(23, Width) -> make_row(0, Width, [22, 23]);
start_row(24, Width) -> make_row(0, Width, [23]);
start_row(_, Width) -> zeros(Width).

start(Size, Size) -> [];
start(R, Size) -> [start_row(R, Size) | start(R + 1, Size)].
