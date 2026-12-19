-module(exp3_8).
-export([main/0, main/1]).

%% Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals, n times. Z is
%% the atom z and S(p) is {s, P}.

main() ->
    run(100).

main([]) ->
    run(100);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

add(z, Y) -> Y;
add({s, P}, Y) -> {s, add(P, Y)}.

%% X * Y + Acc
mul(_, z, Acc) -> Acc;
mul(X, {s, P}, Acc) -> mul(X, P, add(X, Acc)).

%% X ^ Y * Acc
pow(_, z, Acc) -> Acc;
pow(X, {s, P}, Acc) -> pow(X, P, mul(X, Acc, z)).

from_int(N) when N < 1 -> z;
from_int(N) -> {s, from_int(N - 1)}.

to_int(z, Acc) -> Acc;
to_int({s, P}, Acc) -> to_int(P, Acc + 1).

rounds(0, Acc) -> Acc;
rounds(I, Acc) ->
    N = pow(from_int(3), from_int(8), from_int(1 + I rem 2)),
    rounds(I - 1, (Acc + to_int(N, 0)) rem 1000000007).
