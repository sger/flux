-module(fasta).
-export([main/0, main/1]).

%% Port of benchmarks/flux/fasta.flx: the Benchmarks Game's fasta, three DNA
%% sequences of 2n, 3n and 5n characters, 60 to a line. The seed is an
%% integer where Flux's is a Float holding the same integer values. Each line
%% is built as a list of bytes, and the lines are written to standard output
%% a block at a time rather than one write per line.

-define(LINES_PER_WRITE, 1024).

alu() ->
    <<"GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA">>.

iub() ->
    [{$a, 0.27}, {$c, 0.12}, {$g, 0.12}, {$t, 0.27}, {$B, 0.02}, {$D, 0.02}, {$H, 0.02},
     {$K, 0.02}, {$M, 0.02}, {$N, 0.02}, {$R, 0.02}, {$S, 0.02}, {$V, 0.02}, {$W, 0.02},
     {$Y, 0.02}].

homo_sapiens() ->
    [{$a, 0.3029549426680}, {$c, 0.1979883004921}, {$g, 0.1975473066391},
     {$t, 0.3015094502008}].

main() ->
    run(1000).

main([]) ->
    run(1000);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    Alu = alu(),
    %% ALU twice, so a line that wraps past its end is one slice.
    AluTwice = <<Alu/binary, Alu/binary>>,
    W0 = line(<<">ONE Homo sapiens alu">>, {[], 0}),
    W1 = repeat(AluTwice, 0, N * 2, W0),
    W2 = line(<<">TWO IUB ambiguity codes">>, W1),
    {Seed, W3} = random(cumulative(iub(), 0.0), 42, N * 3, W2),
    W4 = line(<<">THREE Homo sapiens frequency">>, W3),
    {_, W5} = random(cumulative(homo_sapiens(), 0.0), Seed, N * 5, W4),
    flush(W5).

%% Output: the pending lines, newest first, and how many there are.
line(Line, {Lines, Count}) when Count + 1 >= ?LINES_PER_WRITE ->
    flush({[Line | Lines], Count + 1});
line(Line, {Lines, Count}) ->
    {[Line | Lines], Count + 1}.

flush({Lines, _}) ->
    io:put_chars(lists:foldl(fun(L, Acc) -> [L, $\n | Acc] end, [], Lines)),
    {[], 0}.

%% Each probability replaced by the running sum, added in order.
cumulative([], _) -> [];
cumulative([{C, P} | Rest], Sum) -> [{C, Sum + P} | cumulative(Rest, Sum + P)].

%% The first character whose running sum is above R; the last if none is.
pick([{C, P} | Rest], R) ->
    if
        R < P -> C;
        Rest =:= [] -> C;
        true -> pick(Rest, R)
    end.

next_seed(Seed) -> (Seed * 3877 + 29573) rem 139968.

%% The ALU repeat: line after line of 60, starting where the last one ended.
repeat(_, _, Left, W) when Left =< 0 ->
    W;
repeat(AluTwice, Pos, Left, W) ->
    K = min(Left, 60),
    repeat(AluTwice, (Pos + K) rem 287, Left - K, line(binary:part(AluTwice, Pos, K), W)).

%% A random line of K characters; gives the line and the seed after it.
random_line(_, Seed, 0, Acc) ->
    {lists:reverse(Acc), Seed};
random_line(Fs, Seed, K, Acc) ->
    S = next_seed(Seed),
    random_line(Fs, S, K - 1, [pick(Fs, S / 139968.0) | Acc]).

random(_, Seed, Left, W) when Left =< 0 ->
    {Seed, W};
random(Fs, Seed, Left, W) ->
    K = min(Left, 60),
    {Line, S} = random_line(Fs, Seed, K, []),
    random(Fs, S, Left - K, line(Line, W)).
