-module(constraints).
-export([main/0, main/1]).

%% Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers
%% (bt, bm, bjbt, bjbt', fc) as strict searches. An assignment is
%% {asg, Var, Val}; a label is unknown or {known, Vars}; bj's result is
%% {res, ConflictSet, Count}.

main() ->
    run(10).

main([]) ->
    run(10);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

%% Whether two queens don't attack each other.
rel(I, M, J, K) ->
    M =/= K andalso abs(I - J) =/= abs(M - K).

max_level([{asg, V, _} | _]) -> V;
max_level(_) -> 0.

reverse([], Acc) -> Acc;
reverse([X | Rest], Acc) -> reverse(Rest, [X | Acc]).

elem(_, []) -> false;
elem(X, [Y | YS]) -> X == Y orelse elem(X, YS).

append([], YS) -> YS;
append([X | Rest], YS) -> [X | append(Rest, YS)].

%% YS without the elements of XS.
without([], _) -> [];
without([Y | Rest], XS) ->
    case elem(Y, XS) of
        true -> without(Rest, XS);
        false -> [Y | without(Rest, XS)]
    end.

%% Haskell's union, for lists without repeats.
union(XS, YS) -> append(XS, without(YS, XS)).

is_conflict({known, [_ | _]}) -> true;
is_conflict(_) -> false.

is_solution({known, []}) -> true;
is_solution(_) -> false.

check_complete(S, N) ->
    case max_level(S) == N of
        true -> {known, []};
        false -> unknown
    end.

%% The first earlier assignment, oldest first, that (I, M) conflicts with.
first_conflict(_, _, []) -> [];
first_conflict(I, M, [{asg, J, K} | Rest]) ->
    case rel(I, M, J, K) of
        true -> first_conflict(I, M, Rest);
        false -> [I, J]
    end.

bt_label([], _) -> unknown;
bt_label([{asg, I, M} | Rest] = S, N) ->
    case first_conflict(I, M, reverse(Rest, [])) of
        [] -> check_complete(S, N);
        C -> {known, C}
    end.

%% Backtracking: the solutions below S, whose label is Lab.
bt(S, N, Lab) ->
    case max_level(S) == N of
        true ->
            case is_solution(Lab) of
                true -> 1;
                false -> 0
            end;
        false -> bt_kids(S, N, 1, 0)
    end.

bt_kids(_, N, J, Acc) when J > N -> Acc;
bt_kids(S, N, J, Acc) ->
    bt_kids(S, N, J + 1, Acc + bt_child([{asg, max_level(S) + 1, J} | S], N)).

bt_child(C, N) ->
    Lab = bt_label(C, N),
    case is_conflict(Lab) of
        true -> 0;
        false -> bt(C, N, Lab)
    end.

%% The table of conflicts: a row per variable, an entry per value.
unknowns(0) -> [];
unknowns(K) -> [unknown | unknowns(K - 1)].

empty_rows(0, _) -> [];
empty_rows(K, N) -> [unknowns(N) | empty_rows(K - 1, N)].

empty_table(N) -> [[] | empty_rows(N, N)].

mark(unknown, V, X, Var, Val) ->
    case rel(V, X, Var, Val) of
        true -> unknown;
        false -> {known, [V, Var]}
    end;
mark(C, _, _, _, _) -> C.

fill_row(_, _, [], _, _) -> [];
fill_row(V, X, [C | Rest], Var, Val) ->
    [mark(C, V, X, Var, Val) | fill_row(V, X, Rest, Var, Val + 1)].

fill_rows(_, _, [], _) -> [];
fill_rows(V, X, [Row | Rest], Var) ->
    [fill_row(V, X, Row, Var, 1) | fill_rows(V, X, Rest, Var + 1)].

%% The table for S's children: the rows after S's own, marked with what S's
%% latest assignment rules out.
fill([], Rows) -> Rows;
fill([{asg, V, X} | _], Rows) -> fill_rows(V, X, Rows, V + 1).

tail([_ | Rest]) -> Rest;
tail(_) -> [].

nth([], _) -> unknown;
nth([C | Rest], I) ->
    case I of
        0 -> C;
        _ -> nth(Rest, I - 1)
    end.

%% bm's label.
cached([], _, _) -> unknown;
cached([{asg, _, X} | _] = S, [Row | _], N) ->
    case nth(Row, X - 1) of
        unknown -> check_complete(S, N);
        C -> C
    end;
cached(S, _, N) -> check_complete(S, N).

all_conflicts([]) -> true;
all_conflicts([C | Rest]) -> is_conflict(C) andalso all_conflicts(Rest).

collect([{known, CS} | Rest]) -> union(CS, collect(Rest));
collect(_) -> [].

%% fc's label: the first wiped-out row's conflicts, or else bm's.
wiped([], C) -> C;
wiped([Row | Rest], C) ->
    case all_conflicts(Row) of
        true -> {known, collect(Row)};
        false -> wiped(Rest, C)
    end.

tab_label(S, Tbl, N, true) -> wiped(Tbl, cached(S, Tbl, N));
tab_label(S, Tbl, N, false) -> cached(S, Tbl, N).

%% Backmarking, or with Fc forward checking: the solutions below S.
tab(S, Tbl, N, Fc, Lab) ->
    case max_level(S) == N of
        true ->
            case is_solution(Lab) of
                true -> 1;
                false -> 0
            end;
        false -> tab_kids(S, fill(S, tail(Tbl)), N, Fc, 1, 0)
    end.

tab_kids(_, _, N, _, J, Acc) when J > N -> Acc;
tab_kids(S, CTbl, N, Fc, J, Acc) ->
    tab_kids(S, CTbl, N, Fc, J + 1,
             Acc + tab_child([{asg, max_level(S) + 1, J} | S], CTbl, N, Fc)).

tab_child(C, CTbl, N, Fc) ->
    Lab = tab_label(C, CTbl, N, Fc),
    case is_conflict(Lab) of
        true -> 0;
        false -> tab(C, CTbl, N, Fc, Lab)
    end.

%% Backjumping: S's label, and if it is no conflict, the solutions below S.
bj(S, N) ->
    case bt_label(S, N) of
        {known, CS} ->
            Count = case max_level(S) == N andalso CS == [] of
                true -> 1;
                false -> 0
            end,
            {res, CS, Count};
        unknown -> combine(S, N, 1, [])
    end.

%% nofib's combine over S's children.
combine(_, N, J, Acc) when J > N -> {res, Acc, 0};
combine(S, N, J, Acc) ->
    combine_with(S, N, J, Acc, bj([{asg, max_level(S) + 1, J} | S], N)).

combine_with(S, N, J, Acc, {res, CS, Count}) ->
    case elem(max_level(S) + 1, CS) of
        true -> combine(S, N, J + 1, union(CS, Acc));
        false when CS == [] -> {res, [], Count + bj_rest(S, N, J + 1, 0)};
        false -> {res, CS, 0}
    end.

%% The solutions below S's children from the J-th on.
bj_rest(_, N, J, Acc) when J > N -> Acc;
bj_rest(S, N, J, Acc) ->
    bj_rest(S, N, J + 1, Acc + kept(bj([{asg, max_level(S) + 1, J} | S], N))).

kept({res, [], Count}) -> Count;
kept(_) -> 0.

%% The root is never pruned; bj' keeps no children under a conflict.
bj_root(N, J, _) when J > N -> 0;
bj_root(N, J, Prime) -> bj_root_with(N, J, Prime, bj([{asg, 1, J}], N)).

bj_root_with(N, J, Prime, {res, CS, Count}) ->
    case elem(1, CS) of
        true -> bj_root(N, J + 1, Prime);
        false when CS == [] -> Count + bj_rest([], N, J + 1, 0);
        false when Prime -> 0;
        false -> bj_rest([], N, J + 1, 0)
    end.

solve_all(N) ->
    T = empty_table(N),
    bt([], N, unknown) + tab([], T, N, false, unknown) + bj_root(N, 1, false)
        + bj_root(N, 1, true) + tab([], T, N, true, {known, []}).

rounds(0, Acc) -> Acc;
rounds(I, Acc) -> rounds(I - 1, Acc + solve_all(6 + I rem 3)).
