-module(rec_sudan).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.

main() ->
    start(10000000).

main([]) ->
    start(10000000);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [repeat(N, 0)]).

repeat(0, Last) -> Last;
repeat(K, _) -> repeat(K - 1, sudan(2, 2, 2)).

sudan(0, X, Y) -> X + Y;
sudan(_, X, 0) -> X;
sudan(N, X, Y) ->
    Inner = sudan(N, X, Y - 1),
    sudan(N - 1, Inner, Inner + Y).
