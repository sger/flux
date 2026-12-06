-module(rec_ack).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_ack_direct.flx: sandmark's rec_seq_ack.

main() ->
    start(11).

main([]) ->
    start(11);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [ack(3, N)]).

ack(0, N) -> N + 1;
ack(M, 0) -> ack(M - 1, 1);
ack(M, N) -> ack(M - 1, ack(M, N - 1)).
