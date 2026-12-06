-module(rec_evenodd).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's rec_seq_evenodd.

main() ->
    start(500000000).

main([]) ->
    start(500000000);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~p~n", [even(N) andalso not odd(N)]).

even(0) -> true;
even(N) -> odd(N - 1).

odd(0) -> false;
odd(N) -> even(N - 1).
