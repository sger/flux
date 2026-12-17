-module(hamming).
-export([main/0, main/1]).

%% Port of benchmarks/flux/hamming.flx. 10^17 is below 2^59, where Erlang's
%% integers stop being machine words.

main() ->
    run(100).

main([]) ->
    run(100);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

merge([X | XT] = Xs, [Y | YT] = Ys) ->
    if
        X =< Y -> [X | merge(XT, Ys)];
        true -> [Y | merge(Xs, YT)]
    end;
merge(Xs, []) -> Xs;
merge([], Ys) -> Ys.

%% The elements of Xs times P that stay within the limit.
scale([X | XT], P, Limit) when X =< Limit div P -> [X * P | scale(XT, P, Limit)];
scale(_, _, _) -> [].

%% Xs, and every product of an element with a power of P.
close([], _, _) -> [];
close(Xs, P, Limit) -> merge(Xs, close(scale(Xs, P, Limit), P, Limit)).

hamming(Limit) ->
    close(close(close([1], 2, Limit), 3, Limit), 5, Limit).

sum_mod([X | XT], Acc) -> sum_mod(XT, (Acc * 31 + X) rem 1000000007);
sum_mod([], Acc) -> Acc.

rounds(0, Acc) -> Acc;
rounds(I, Acc) ->
    Sum = sum_mod(hamming(100000000000000000 - I), 0),
    rounds(I - 1, (Acc + Sum) rem 1000000007).
