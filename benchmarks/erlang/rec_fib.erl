-module(rec_fib).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_fib_direct.flx: sandmark's rec_seq_fib.

main() ->
    start(40).

main([]) ->
    start(40);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [fib(N)]).

fib(N) when N < 2 -> N;
fib(N) -> fib(N - 1) + fib(N - 2).
