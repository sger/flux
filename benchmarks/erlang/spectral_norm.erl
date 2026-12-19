-module(spectral_norm).
-export([main/0, main/1]).

%% Port of benchmarks/flux/spectral_norm.flx: the Benchmarks Game's
%% spectral-norm by ten rounds of the power method on A^T A. Vectors are
%% lists, walked in index order, where Flux indexes arrays; the Float index
%% beside each Int is float(I), the same value Flux carries. Prints the norm's
%% nine rounded decimals as a whole number.

main() ->
    run(100).

main([]) ->
    run(100);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [round(power(lists:duplicate(N, 1.0), 10, N) * 1.0e9)]).

a(Fi, Fj) ->
    1.0 / ((Fi + Fj) * (Fi + Fj + 1.0) / 2.0 + Fi + 1.0).

%% sum over j of A(i, j) * u[j]
row([], _, _, Sum) -> Sum;
row([U | Us], Fi, Fj, Sum) -> row(Us, Fi, Fj + 1.0, Sum + a(Fi, Fj) * U).

%% sum over j of A(j, i) * u[j]
col([], _, _, Sum) -> Sum;
col([U | Us], Fi, Fj, Sum) -> col(Us, Fi, Fj + 1.0, Sum + a(Fj, Fi) * U).

times(_, N, N, _, Acc) -> lists:reverse(Acc);
times(U, I, N, Fi, Acc) -> times(U, I + 1, N, Fi + 1.0, [row(U, Fi, 0.0, 0.0) | Acc]).

times_t(_, N, N, _, Acc) -> lists:reverse(Acc);
times_t(U, I, N, Fi, Acc) -> times_t(U, I + 1, N, Fi + 1.0, [col(U, Fi, 0.0, 0.0) | Acc]).

times_at_a(U, N) ->
    times_t(times(U, 0, N, 0.0, []), 0, N, 0.0, []).

dot([], [], Sum) -> Sum;
dot([U | Us], [V | Vs], Sum) -> dot(Us, Vs, Sum + U * V).

%% Ten rounds of v = AtA u, u = AtA v; the norm is sqrt(u.v / v.v).
power(U, Round, N) ->
    V = times_at_a(U, N),
    U2 = times_at_a(V, N),
    case Round of
        1 -> math:sqrt(dot(U2, V, 0.0) / dot(V, V, 0.0));
        _ -> power(U2, Round - 1, N)
    end.
