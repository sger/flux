-module(rec_motzkin).
-export([main/0, main/1]).

%% Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's rec_seq_motzkin.

main() ->
    start(21).

main([]) ->
    start(21);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [motz(N)]).

sum(_, I, Stop, Acc) when I > Stop -> Acc;
sum(F, I, Stop, Acc) -> sum(F, I + 1, Stop, Acc + F(I)).

motz(N) when N =< 1 -> 1;
motz(N) ->
    Limit = N - 2,
    Product = fun(I) -> motz(I) * motz(Limit - I) end,
    motz(N - 1) + sum(Product, 0, Limit, 0).
