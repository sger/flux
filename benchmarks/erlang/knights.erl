-module(knights).
-export([main/0, main/1]).

%% Port of benchmarks/flux/knights.flx: a knight's tour of an 8 x 8 board by
%% Warnsdorff's rule, with the visited squares kept in a list. Prints a hash
%% of every tour's path.

main() ->
    run(10).

main([]) ->
    run(10);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

moves() ->
    [{move, 1, 2}, {move, 2, 1}, {move, 2, -1}, {move, 1, -2},
     {move, -1, -2}, {move, -2, -1}, {move, -2, 1}, {move, -1, 2}].

member(_, []) -> false;
member(X, [Y | YS]) -> X == Y orelse member(X, YS).

%% Whether the knight can land on (R, C): on the board and not yet visited.
free(R, C, N, Path) ->
    R >= 0 andalso R < N andalso C >= 0 andalso C < N andalso not member(R * N + C, Path).

degree(_, _, _, _, [], Acc) -> Acc;
degree(R, C, N, Path, [{move, DR, DC} | Rest], Acc) ->
    Acc1 = case free(R + DR, C + DC, N, Path) of
        true -> Acc + 1;
        false -> Acc
    end,
    degree(R, C, N, Path, Rest, Acc1).

%% The free square with the fewest onward moves, or -1 if there is none.
best(_, _, _, _, [], Sq, _) -> Sq;
best(R, C, N, Path, [{move, DR, DC} | Rest], Sq, Deg) ->
    case free(R + DR, C + DC, N, Path) of
        true ->
            pick(R, C, N, Path, Rest, Sq, Deg, (R + DR) * N + C + DC,
                 degree(R + DR, C + DC, N, Path, moves(), 0));
        false ->
            best(R, C, N, Path, Rest, Sq, Deg)
    end.

pick(R, C, N, Path, MS, _, Deg, Cand, D) when D < Deg -> best(R, C, N, Path, MS, Cand, D);
pick(R, C, N, Path, MS, Sq, Deg, _, _) -> best(R, C, N, Path, MS, Sq, Deg).

tour(Sq, N, Path) ->
    Next = best(Sq div N, Sq rem N, N, Path, moves(), -1, 9),
    if
        Next < 0 -> Path;
        true -> tour(Next, N, [Next | Path])
    end.

hash([], Acc) -> Acc;
hash([Sq | Rest], Acc) -> hash(Rest, (Acc * 67 + Sq + 1) rem 1000000007).

rounds(0, Acc) -> Acc;
rounds(I, Acc) ->
    Start = I rem 64,
    rounds(I - 1, (Acc + hash(tour(Start, 8, [Start]), 0)) rem 1000000007).
