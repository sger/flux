-module(handler_sieve).
-export([main/0, main/1]).

%% Port of benchmarks/flux/handler_sieve_direct.flx: each number is tested
%% against the primes found so far, newest first, as the handlers test it.

main() ->
    start(60000).

main([]) ->
    start(60000);
main([Arg | _]) ->
    start(list_to_integer(Arg)).

start(N) ->
    io:format("~b~n", [primes(2, N, 0, [])]).

primes(I, N, Acc, _) when I >= N -> Acc;
primes(I, N, Acc, Found) ->
    case no_divisor(I, Found) of
        true -> primes(I + 1, N, Acc + I, [I | Found]);
        false -> primes(I + 1, N, Acc, Found)
    end.

no_divisor(_, []) -> true;
no_divisor(E, [P | Rest]) ->
    case E rem P of
        0 -> false;
        _ -> no_divisor(E, Rest)
    end.
