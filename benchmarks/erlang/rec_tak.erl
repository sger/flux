-module(rec_tak).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_tak_direct.flx: sandmark's rec_seq_tak.

main() ->
    start(40).

main([]) ->
    start(40);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [tak(N, 20, 11)]).

tak(X, Y, Z) when Y < X -> tak(tak(X - 1, Y, Z), tak(Y - 1, Z, X), tak(Z - 1, X, Y));
tak(_, _, Z) -> Z.
