-module(k_nucleotide).
-export([main/0, main/1]).

%% Port of benchmarks/flux/k_nucleotide.flx: the Benchmarks Game's
%% k-nucleotide on a sequence of n characters built from fasta's Homo sapiens
%% frequencies and generator, from seed 42. Each count table is a map keyed
%% by binary (the Flux program uses its persistent Map keyed by String); a
%% key is a sub-binary of the sequence. The sequence is built by appending to
%% a binary, where Flux joins one-character strings by halves.

main() ->
    run(10000).

main([]) ->
    run(10000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Seq = sequence(cumulative(homo_sapiens(), 0.0), 42, N, <<>>),
    sorted_counts(Seq, 1),
    sorted_counts(Seq, 2),
    count_of(Seq, <<"GGT">>),
    count_of(Seq, <<"GGTA">>),
    count_of(Seq, <<"GGTATT">>),
    count_of(Seq, <<"GGTATTTTAATT">>),
    count_of(Seq, <<"GGTATTTTAATTTATAGT">>).

%% fasta's Homo sapiens frequencies.
homo_sapiens() ->
    [{$A, 0.3029549426680}, {$C, 0.1979883004921}, {$G, 0.1975473066391},
     {$T, 0.3015094502008}].

%% Each probability replaced by the running sum, added in order, as fasta does.
cumulative([], _) -> [];
cumulative([{C, P} | Rest], Sum) -> [{C, Sum + P} | cumulative(Rest, Sum + P)].

pick([{C, P} | Rest], R) ->
    if
        R < P -> C;
        Rest =:= [] -> C;
        true -> pick(Rest, R)
    end.

next_seed(Seed) -> (Seed * 3877 + 29573) rem 139968.

sequence(_, _, 0, Acc) ->
    Acc;
sequence(Fs, Seed, Left, Acc) ->
    S = next_seed(Seed),
    C = pick(Fs, S / 139968.0),
    sequence(Fs, S, Left - 1, <<Acc/binary, C>>).

count_from(_, _, I, Last, Table) when I > Last ->
    Table;
count_from(Seq, K, I, Last, Table) ->
    Key = binary:part(Seq, I, K),
    Table2 = case Table of
        #{Key := C} -> Table#{Key := C + 1};
        _ -> Table#{Key => 1}
    end,
    count_from(Seq, K, I + 1, Last, Table2).

frequencies(Seq, K) ->
    count_from(Seq, K, 0, byte_size(Seq) - K, #{}).

%% Higher count first; on a tie, the name first in byte order.
before({Ka, Ca}, {Kb, Cb}) ->
    if
        Ca == Cb -> Ka < Kb;
        true -> Ca > Cb
    end.

insert(E, []) -> [E];
insert(E, [X | Rest] = Sorted) ->
    case before(E, X) of
        true -> [E | Sorted];
        false -> [X | insert(E, Rest)]
    end.

entries([], Acc) -> Acc;
entries([E | Rest], Acc) -> entries(Rest, insert(E, Acc)).

sorted_counts(Seq, K) ->
    Table = frequencies(Seq, K),
    lists:foreach(fun({Key, C}) -> io:format("~s ~b~n", [Key, C]) end,
                  entries(maps:to_list(Table), [])).

count_of(Seq, Fragment) ->
    Table = frequencies(Seq, byte_size(Fragment)),
    C = maps:get(Fragment, Table, 0),
    io:format("~b ~s~n", [C, Fragment]).
