-module(chameneos).
-export([main/0, main/1]).

%% Port of benchmarks/flux/chameneos.flx, after the Benchmarks Game's
%% chameneos-redux: creature processes ask a mall process for a meeting, the
%% mall pairs two requests and answers both creatures with the complement of
%% their colours, and after n meetings it turns every request away. Each
%% creature sends the main process its count of meetings, and the program
%% prints the complement table and the total meetings of a game of 3
%% creatures and of a game of 10, both 2n. A request carries the creature's
%% pid and colour where Flux packs an id and colour into one integer, and
%% the mall answers a creature's pid rather than its reply channel.

main() ->
    run(600).

main([]) ->
    run(600);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    table(),
    io:format("~b~n", [game(N, [0, 1, 2])]),
    io:format("~b~n", [game(N, [0, 1, 2, 1, 2, 0, 1, 2, 1, 0])]).

complement(A, A) -> A;
complement(A, B) -> 3 - A - B.

name(0) -> "blue";
name(1) -> "red";
name(2) -> "yellow".

table() ->
    io:put_chars([[name(A), " + ", name(B), " -> ", name(complement(A, B)), $\n]
                  || A <- [0, 1, 2], B <- [0, 1, 2]]).

game(N, Colours) ->
    Creatures = length(Colours),
    Main = self(),
    Mall = spawn(fun() -> mall(N, 0, Creatures, none) end),
    [spawn(fun() -> creature(Mall, Main, C, 0) end) || C <- Colours],
    collect(Creatures, 0).

%% `Waiting` is the request waiting for a partner, or `none`.
mall(_, Creatures, Creatures, _) ->
    ok;
mall(Left, Stopped, Creatures, Waiting) ->
    receive
        {meet, Pid, Colour} ->
            serve(Left, Stopped, Creatures, Waiting, Pid, Colour)
    end.

serve(0, Stopped, Creatures, Waiting, Pid, _) ->
    Pid ! stop,
    mall(0, Stopped + 1, Creatures, Waiting);
serve(Left, Stopped, Creatures, none, Pid, Colour) ->
    mall(Left, Stopped, Creatures, {Pid, Colour});
serve(Left, Stopped, Creatures, {Other, OtherColour}, Pid, Colour) ->
    C = complement(OtherColour, Colour),
    Other ! {colour, C},
    Pid ! {colour, C},
    mall(Left - 1, Stopped, Creatures, none).

creature(Mall, Main, Colour, Met) ->
    Mall ! {meet, self(), Colour},
    receive
        {colour, C} -> creature(Mall, Main, C, Met + 1);
        stop -> Main ! {done, Met}
    end.

collect(0, Sum) ->
    Sum;
collect(K, Sum) ->
    receive
        {done, M} -> collect(K - 1, Sum + M)
    end.
