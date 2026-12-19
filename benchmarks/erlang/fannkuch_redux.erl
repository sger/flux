-module(fannkuch_redux).
-export([main/0, main/1]).

%% Port of benchmarks/flux/fannkuch_redux.flx: the Benchmarks Game's
%% fannkuch-redux, visiting the permutations in the reference programs'
%% order. The permutation and the counters are tuples updated with
%% setelement, where Flux updates its arrays in place; each setelement copies
%% the tuple. As in Flux, the flips work on a copy of the permutation.

main() ->
    run(7).

main([]) ->
    run(7);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Zeros = identity(N),
    {Sum, Best} = run(identity(N), Zeros, N, N, false, 0, 0),
    io:format("~b~n~b~n", [Sum, Best]).

%% Tuples are 1-based; the Flux program's index I is element I + 1.
at(Xs, I) -> element(I + 1, Xs).

put(Xs, I, V) -> setelement(I + 1, Xs, V).

%% Reverses Xs[I..J], both ends included.
reverse(Xs, I, J) when I < J ->
    A = at(Xs, I),
    B = at(Xs, J),
    reverse(put(put(Xs, I, B), J, A), I + 1, J - 1);
reverse(Xs, _, _) ->
    Xs.

flips(Perm, N) ->
    case at(Perm, 0) of
        0 -> N;
        K -> flips(reverse(Perm, 0, K), N + 1)
    end.

%% Count[I] = I + 1 for I < R - 1: the counters below R start again.
reset(Count, 1) -> Count;
reset(Count, R) -> reset(put(Count, R - 1, R), R - 1).

%% Moves Perm[0] to position R, shifting Perm[1..R] down by one.
rotate(Perm, I, R, First) when I < R ->
    rotate(put(Perm, I, at(Perm, I + 1)), I + 1, R, First);
rotate(Perm, _, R, First) ->
    put(Perm, R, First).

%% The next permutation, and the R it leaves, or done after the last one.
advance(_, _, N, N) ->
    done;
advance(Perm, Count, R, N) ->
    Rotated = rotate(Perm, 0, R, at(Perm, 0)),
    Left = at(Count, R) - 1,
    Count2 = put(Count, R, Left),
    if
        Left > 0 -> {next, Rotated, Count2, R};
        true -> advance(Rotated, Count2, R + 1, N)
    end.

run(Perm, Count, R, N, Odd, Checksum, Most) ->
    Count2 = reset(Count, R),
    F = flips(Perm, 0),
    Sum = case Odd of
        true -> Checksum - F;
        false -> Checksum + F
    end,
    Best = if
        F > Most -> F;
        true -> Most
    end,
    case advance(Perm, Count2, 1, N) of
        done -> {Sum, Best};
        {next, P, C, R2} -> run(P, C, R2, N, not Odd, Sum, Best)
    end.

identity(N) -> list_to_tuple(lists:seq(0, N - 1)).
