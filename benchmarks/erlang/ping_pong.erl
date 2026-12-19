-module(ping_pong).
-export([main/0, main/1]).

%% Port of benchmarks/flux/ping_pong.flx: two processes pass a number back
%% and forth n times. The pinger sends 1..n and waits for each answer, the
%% ponger answers each with one more, and the program prints how many the
%% ponger answered and the sum of the answers. A message and its reply
%% stand in for the two rendezvous channels, and a stop message for closing
%% the ping channel.

main() ->
    run(1000).

main([]) ->
    run(1000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Main = self(),
    Ponger = spawn(fun() -> Main ! {ponger, ponger(0)} end),
    spawn(fun() -> Main ! {pinger, pinger(Ponger, 1, N, 0)} end),
    Count = receive {ponger, C} -> C end,
    Sum = receive {pinger, S} -> S end,
    io:format("~b~n~b~n", [Count, Sum]).

pinger(Ponger, I, N, Sum) when I > N ->
    Ponger ! stop,
    Sum;
pinger(Ponger, I, N, Sum) ->
    Ponger ! {ping, self(), I},
    receive
        {pong, V} -> pinger(Ponger, I + 1, N, Sum + V)
    end.

ponger(Count) ->
    receive
        {ping, From, V} ->
            From ! {pong, V + 1},
            ponger(Count + 1);
        stop ->
            Count
    end.
