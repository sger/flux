-module(clausify).
-export([main/0, main/1]).

%% Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
%% rewriting it in passes. Formulas are {sym, S}, {'not', P}, {dis, P, Q},
%% {con, P, Q}, {imp, P, Q} and {eqv, P, Q}; a clause is {clause, Pos, Neg}.

main() ->
    run(10).

main([]) ->
    run(10);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

elim({sym, S}) -> {sym, S};
elim({'not', P}) -> {'not', elim(P)};
elim({dis, P, Q}) -> {dis, elim(P), elim(Q)};
elim({con, P, Q}) -> {con, elim(P), elim(Q)};
elim({imp, P, Q}) -> {dis, {'not', elim(P)}, elim(Q)};
elim({eqv, P, Q}) -> {con, elim({imp, P, Q}), elim({imp, Q, P})}.

negin({'not', {dis, P, Q}}) -> {con, negin({'not', P}), negin({'not', Q})};
negin({'not', {con, P, Q}}) -> {dis, negin({'not', P}), negin({'not', Q})};
negin({'not', {'not', P}}) -> negin(P);
negin({dis, P, Q}) -> {dis, negin(P), negin(Q)};
negin({con, P, Q}) -> {con, negin(P), negin(Q)};
negin(F) -> F.

conjunct({con, _, _}) -> true;
conjunct(_) -> false.

disin({dis, P, {con, Q, R}}) -> {con, disin({dis, P, Q}), disin({dis, P, R})};
disin({dis, {con, P, Q}, R}) -> {con, disin({dis, P, R}), disin({dis, Q, R})};
disin({dis, P, Q}) -> disin_parts(disin(P), disin(Q));
disin({con, P, Q}) -> {con, disin(P), disin(Q)};
disin(F) -> F.

disin_parts(DP, DQ) ->
    case conjunct(DP) orelse conjunct(DQ) of
        true -> disin({dis, DP, DQ});
        false -> {dis, DP, DQ}
    end.

split({con, P, Q}, Acc) -> split(P, split(Q, Acc));
split(F, Acc) -> [F | Acc].

insert(X, []) -> [X];
insert(X, [Y | YS] = XS) ->
    if
        X < Y -> [X | XS];
        X > Y -> [Y | insert(X, YS)];
        true -> XS
    end.

clause({dis, P, Q}, C) -> clause(P, clause(Q, C));
clause({sym, S}, {clause, Pos, Neg}) -> {clause, insert(S, Pos), Neg};
clause({'not', {sym, S}}, {clause, Pos, Neg}) -> {clause, Pos, insert(S, Neg)};
clause(_, C) -> C.

member(_, []) -> false;
member(X, [Y | YS]) -> X == Y orelse member(X, YS).

taut([], _) -> false;
taut([X | XS], Neg) -> member(X, Neg) orelse taut(XS, Neg).

compare_lists([], []) -> 0;
compare_lists([], _) -> -1;
compare_lists([_ | _], []) -> 1;
compare_lists([X | XT], [Y | YT]) ->
    if
        X < Y -> -1;
        X > Y -> 1;
        true -> compare_lists(XT, YT)
    end.

compare_clauses({clause, AP, AN}, {clause, BP, BN}) ->
    then_compare(compare_lists(AP, BP), AN, BN).

then_compare(0, XS, YS) -> compare_lists(XS, YS);
then_compare(C, _, _) -> C.

insert_clause(C, []) -> [C];
insert_clause(C, [D | DS] = CS) -> insert_at(compare_clauses(C, D), C, D, DS, CS).

insert_at(O, C, _, _, CS) when O < 0 -> [C | CS];
insert_at(O, C, D, DS, _) when O > 0 -> [D | insert_clause(C, DS)];
insert_at(_, _, _, _, CS) -> CS.

unicl([]) -> [];
unicl([F | Rest]) -> add_clause(clause(F, {clause, [], []}), unicl(Rest)).

add_clause({clause, Pos, Neg} = C, X) ->
    case taut(Pos, Neg) of
        true -> X;
        false -> insert_clause(C, X)
    end.

hash_list([], Acc) -> Acc;
hash_list([X | XT], Acc) -> hash_list(XT, (Acc * 31 + X + 1) rem 1000000007).

hash_clauses([], Acc) -> Acc;
hash_clauses([{clause, Pos, Neg} | Rest], Acc) ->
    hash_clauses(Rest, hash_list(Neg, hash_list(Pos, Acc) * 7 + 3)).

formula(S) ->
    A = {sym, S},
    Three = {eqv, A, {eqv, A, A}},
    {eqv, Three, {eqv, Three, Three}}.

clausify(F) ->
    unicl(split(disin(negin(elim(F))), [])).

rounds(0, Acc) -> Acc;
rounds(I, Acc) ->
    rounds(I - 1, (Acc + hash_clauses(clausify(formula(I rem 26)), 0)) rem 1000000007).
