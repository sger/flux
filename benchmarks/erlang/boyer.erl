-module(boyer).
-export([main/0, main/1]).

%% Port of benchmarks/flux/boyer.flx: nofib's boyer, the Gabriel benchmark,
%% with each symbol's lemmas in a tuple built once and read by element/2.
%% Terms are {var, I} and {func, F, Args}; symbol numbers are the Flux ones.

-define(VA, {var, 0}).
-define(VB, {var, 1}).
-define(VC, {var, 2}).
-define(VD, {var, 3}).
-define(VX, {var, 4}).
-define(VY, {var, 5}).
-define(VZ, {var, 6}).
-define(VU, {var, 7}).
-define(VW, {var, 8}).

-define(K_FALSE, {func, 20, []}).
-define(K_FOUR, {func, 21, []}).
-define(K_NIL, {func, 33, []}).
-define(K_ONE, {func, 38, []}).
-define(K_TRUE, {func, 46, []}).
-define(K_TWO, {func, 47, []}).
-define(K_ZERO, {func, 48, []}).

main() ->
    run(10).

main([]) ->
    run(10);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, build_table(0, []), 0)]).

add1(A) -> {func, 9, [A]}.
and_(A, B) -> {func, 10, [A, B]}.
append(A, B) -> {func, 11, [A, B]}.
cons(A, B) -> {func, 12, [A, B]}.
consp(A) -> {func, 13, [A]}.
difference(A, B) -> {func, 14, [A, B]}.
divides(A, B) -> {func, 15, [A, B]}.
equal(A, B) -> {func, 16, [A, B]}.
even_(A) -> {func, 17, [A]}.
exp_(A, B) -> {func, 18, [A, B]}.
f(A) -> {func, 19, [A]}.
gcd_(A, B) -> {func, 22, [A, B]}.
greatereqp(A, B) -> {func, 23, [A, B]}.
greaterp(A, B) -> {func, 24, [A, B]}.
if_(A, B, C) -> {func, 25, [A, B, C]}.
iff(A, B) -> {func, 26, [A, B]}.
implies(A, B) -> {func, 27, [A, B]}.
length_(A) -> {func, 28, [A]}.
lesseqp(A, B) -> {func, 29, [A, B]}.
lessp(A, B) -> {func, 30, [A, B]}.
listp(A) -> {func, 31, [A]}.
member(A, B) -> {func, 32, [A, B]}.
nilp(A) -> {func, 34, [A]}.
nlistp(A) -> {func, 35, [A]}.
not_(A) -> {func, 36, [A]}.
odd_(A) -> {func, 37, [A]}.
or_(A, B) -> {func, 39, [A, B]}.
plus(A, B) -> {func, 40, [A, B]}.
quotient(A, B) -> {func, 41, [A, B]}.
remainder(A, B) -> {func, 42, [A, B]}.
reverse_(A) -> {func, 43, [A]}.
sub1(A) -> {func, 44, [A]}.
times(A, B) -> {func, 45, [A, B]}.
zerop(A) -> {func, 49, [A]}.

lemma(L, R) -> {lemma, L, R}.

lemmas_of(10) ->
    [lemma(and_(?VX, ?VY), if_(?VX, if_(?VY, ?K_TRUE, ?K_FALSE), ?K_FALSE))];
lemmas_of(11) ->
    [lemma(append(append(?VX, ?VY), ?VZ), append(?VX, append(?VY, ?VZ)))];
lemmas_of(13) ->
    [lemma(consp(cons(?VX, ?VY)), ?K_TRUE)];
lemmas_of(14) ->
    [lemma(difference(?VX, ?VX), ?K_ZERO),
     lemma(difference(plus(?VX, ?VY), ?VX), ?VY),
     lemma(difference(plus(?VY, ?VX), ?VX), ?VY),
     lemma(difference(plus(?VX, ?VY), plus(?VX, ?VZ)), difference(?VY, ?VZ)),
     lemma(difference(plus(?VY, plus(?VX, ?VZ)), ?VX), plus(?VY, ?VZ)),
     lemma(difference(add1(plus(?VY, ?VZ)), ?VZ), add1(?VY)),
     lemma(difference(add1(add1(?VX)), ?K_TWO), ?VX)];
lemmas_of(15) ->
    [lemma(divides(?VX, ?VY), zerop(remainder(?VY, ?VX)))];
lemmas_of(16) ->
    [lemma(equal(plus(?VX, ?VY), ?K_ZERO), and_(zerop(?VX), zerop(?VY))),
     lemma(equal(plus(?VX, ?VY), plus(?VX, ?VZ)), equal(?VY, ?VZ)),
     lemma(equal(?K_ZERO, difference(?VX, ?VY)), not_(lessp(?VY, ?VX))),
     lemma(equal(?VX, difference(?VX, ?VY)), or_(equal(?VX, ?K_ZERO), zerop(?VY))),
     lemma(equal(times(?VX, ?VY), ?K_ZERO), or_(zerop(?VX), zerop(?VY))),
     lemma(equal(append(?VX, ?VY), append(?VX, ?VZ)), equal(?VY, ?VZ)),
     lemma(equal(?VY, times(?VX, ?VY)), or_(equal(?VY, ?K_ZERO), equal(?VX, ?K_ONE))),
     lemma(equal(?VX, times(?VX, ?VY)), or_(equal(?VX, ?K_ZERO), equal(?VY, ?K_ONE))),
     lemma(equal(times(?VX, ?VY), ?K_ONE), and_(equal(?VX, ?K_ONE), equal(?VY, ?K_ONE))),
     lemma(equal(difference(?VX, ?VY), difference(?VZ, ?VY)),
           if_(lessp(?VX, ?VY), not_(lessp(?VY, ?VZ)),
               if_(lessp(?VZ, ?VY), not_(lessp(?VY, ?VX)), equal(?VX, ?VZ)))),
     lemma(equal(lessp(?VX, ?VY), ?VZ),
           if_(lessp(?VX, ?VY), equal(?K_TRUE, ?VZ), equal(?K_FALSE, ?VZ)))];
lemmas_of(17) ->
    [lemma(even_(?VX), if_(zerop(?VX), ?K_TRUE, odd_(sub1(?VX))))];
lemmas_of(18) ->
    [lemma(exp_(?VX, plus(?VY, ?VZ)), times(exp_(?VX, ?VY), exp_(?VX, ?VZ))),
     lemma(exp_(?VX, times(?VY, ?VZ)), exp_(exp_(?VX, ?VY), ?VZ))];
lemmas_of(21) ->
    [lemma(?K_FOUR, add1(add1(?K_TWO)))];
lemmas_of(22) ->
    [lemma(gcd_(?VX, ?VY), gcd_(?VY, ?VX)),
     lemma(gcd_(times(?VX, ?VZ), times(?VY, ?VZ)), times(?VZ, gcd_(?VX, ?VY)))];
lemmas_of(23) ->
    [lemma(greatereqp(?VX, ?VY), not_(lessp(?VX, ?VY)))];
lemmas_of(24) ->
    [lemma(greaterp(?VX, ?VY), lessp(?VY, ?VX))];
lemmas_of(25) ->
    [lemma(if_(if_(?VX, ?VY, ?VZ), ?VU, ?VW),
           if_(?VX, if_(?VY, ?VU, ?VW), if_(?VZ, ?VU, ?VW)))];
lemmas_of(26) ->
    [lemma(iff(?VX, ?VY), and_(implies(?VX, ?VY), implies(?VY, ?VX)))];
lemmas_of(27) ->
    [lemma(implies(?VX, ?VY), if_(?VX, if_(?VY, ?K_TRUE, ?K_FALSE), ?K_TRUE))];
lemmas_of(28) ->
    [lemma(length_(reverse_(?VX)), length_(?VX)),
     lemma(length_(cons(?VX, cons(?VY, cons(?VZ, cons(?VU, ?VW))))),
           plus(?K_FOUR, length_(?VW)))];
lemmas_of(29) ->
    [lemma(lesseqp(?VX, ?VY), not_(lessp(?VY, ?VX)))];
lemmas_of(30) ->
    [lemma(lessp(remainder(?VX, ?VY), ?VY), not_(zerop(?VY))),
     lemma(lessp(quotient(?VX, ?VY), ?VX), and_(not_(zerop(?VX)), lessp(?K_ONE, ?VY))),
     lemma(lessp(plus(?VX, ?VY), plus(?VX, ?VZ)), lessp(?VY, ?VZ)),
     lemma(lessp(times(?VX, ?VZ), times(?VY, ?VZ)), and_(not_(zerop(?VZ)), lessp(?VX, ?VY))),
     lemma(lessp(?VY, plus(?VX, ?VY)), not_(zerop(?VX)))];
lemmas_of(31) ->
    [lemma(listp(?VX), or_(nilp(?VX), consp(?VX)))];
lemmas_of(32) ->
    [lemma(member(?VX, append(?VY, ?VZ)), or_(member(?VX, ?VY), member(?VX, ?VZ))),
     lemma(member(?VX, reverse_(?VY)), member(?VX, ?VY))];
lemmas_of(34) ->
    [lemma(nilp(?VX), equal(?VX, ?K_NIL))];
lemmas_of(35) ->
    [lemma(nlistp(?VX), not_(listp(?VX)))];
lemmas_of(36) ->
    [lemma(not_(?VX), if_(?VX, ?K_FALSE, ?K_TRUE))];
lemmas_of(37) ->
    [lemma(odd_(?VX), even_(sub1(?VX)))];
lemmas_of(38) ->
    [lemma(?K_ONE, add1(?K_ZERO))];
lemmas_of(39) ->
    [lemma(or_(?VX, ?VY), if_(?VX, ?K_TRUE, if_(?VY, ?K_TRUE, ?K_FALSE)))];
lemmas_of(40) ->
    [lemma(plus(plus(?VX, ?VY), ?VZ), plus(?VX, plus(?VY, ?VZ))),
     lemma(plus(remainder(?VX, ?VY), times(?VY, quotient(?VX, ?VY))), ?VX),
     lemma(plus(?VX, add1(?VY)), add1(plus(?VX, ?VY)))];
lemmas_of(41) ->
    [lemma(quotient(plus(?VX, plus(?VX, ?VY)), ?K_TWO), plus(?VX, quotient(?VY, ?K_TWO))),
     lemma(quotient(times(?VY, ?VX), ?VY), if_(zerop(?VY), ?K_ZERO, ?VX))];
lemmas_of(42) ->
    [lemma(remainder(?VX, ?K_ONE), ?K_ZERO),
     lemma(remainder(?VX, ?VX), ?K_ZERO),
     lemma(remainder(times(?VX, ?VY), ?VX), ?K_ZERO),
     lemma(remainder(times(?VX, ?VY), ?VY), ?K_ZERO)];
lemmas_of(43) ->
    [lemma(reverse_(append(?VX, ?VY)), append(reverse_(?VY), reverse_(?VX)))];
lemmas_of(44) ->
    [lemma(sub1(add1(?VX)), ?VX)];
lemmas_of(45) ->
    [lemma(times(?VX, plus(?VY, ?VZ)), plus(times(?VX, ?VY), times(?VX, ?VZ))),
     lemma(times(times(?VX, ?VY), ?VZ), times(?VX, times(?VY, ?VZ))),
     lemma(times(?VX, difference(?VY, ?VZ)), difference(times(?VY, ?VX), times(?VZ, ?VX))),
     lemma(times(?VX, add1(?VY)), plus(?VX, times(?VX, ?VY)))];
lemmas_of(47) ->
    [lemma(?K_TWO, add1(?K_ONE))];
lemmas_of(49) ->
    [lemma(zerop(?VX), equal(?VX, ?K_ZERO))];
lemmas_of(_) ->
    [].

%% The table is a tuple: symbol F's lemmas are element F + 1.
build_table(50, Acc) -> list_to_tuple(lists:reverse(Acc));
build_table(Id, Acc) -> build_table(Id + 1, [lemmas_of(Id) | Acc]).

get_or(Table, F) when F >= 0, F < tuple_size(Table) -> element(F + 1, Table);
get_or(_, _) -> [].

term_eq({var, I}, {var, J}) -> I == J;
term_eq({func, F1, AS1}, {func, F2, AS2}) -> F1 == F2 andalso terms_eq(AS1, AS2);
term_eq(_, _) -> false.

terms_eq([], []) -> true;
terms_eq([X | XT], [Y | YT]) -> term_eq(X, Y) andalso terms_eq(XT, YT);
terms_eq(_, _) -> false.

find(_, []) -> none;
find(V, [{bind, W, T} | Rest]) ->
    case V == W of
        true -> {some, T};
        false -> find(V, Rest)
    end.

%% Match Term1 against the pattern Term2, whose variables Subst may bind.
unify1(Term1, {var, V}, Subst) ->
    case find(V, Subst) of
        {some, T} ->
            case term_eq(Term1, T) of
                true -> {matched, Subst};
                false -> fail
            end;
        none -> {matched, [{bind, V, Term1} | Subst]}
    end;
unify1({func, F1, AS1}, {func, F2, AS2}, Subst) ->
    case F1 == F2 of
        true -> unify_list(AS1, AS2, Subst);
        false -> fail
    end;
unify1(_, _, _) -> fail.

unify_list([], [], Subst) -> {matched, Subst};
unify_list([T1 | Rest1], [T2 | Rest2], Subst) ->
    case unify1(T1, T2, Subst) of
        {matched, S} -> unify_list(Rest1, Rest2, S);
        fail -> fail
    end;
unify_list(_, _, _) -> fail.

apply_subst(Subst, {var, V} = Term) ->
    case find(V, Subst) of
        {some, T} -> T;
        none -> Term
    end;
apply_subst(Subst, {func, F, Args}) -> {func, F, apply_list(Subst, Args)}.

apply_list(_, []) -> [];
apply_list(Subst, [T | Rest]) -> [apply_subst(Subst, T) | apply_list(Subst, Rest)].

rewrite({var, _} = Term, _) -> Term;
rewrite({func, F, Args}, Table) ->
    rewrite_with({func, F, rewrite_list(Args, Table)}, get_or(Table, F), Table).

rewrite_list([], _) -> [];
rewrite_list([T | Rest], Table) -> [rewrite(T, Table) | rewrite_list(Rest, Table)].

rewrite_with(Term, [], _) -> Term;
rewrite_with(Term, [{lemma, Lhs, Rhs} | Rest], Table) ->
    case unify1(Term, Lhs, []) of
        {matched, S} -> rewrite(apply_subst(S, Rhs), Table);
        fail -> rewrite_with(Term, Rest, Table)
    end.

elem(_, []) -> false;
elem(X, [Y | YS]) -> term_eq(X, Y) orelse elem(X, YS).

truep({func, 46, _}, _) -> true;
truep(X, L) -> elem(X, L).

falsep({func, 20, _}, _) -> true;
falsep(X, L) -> elem(X, L).

tautologyp(X, TrueLst, FalseLst) ->
    case truep(X, TrueLst) of
        true -> true;
        false ->
            case falsep(X, FalseLst) of
                true -> false;
                false ->
                    case X of
                        {func, 25, Args} -> taut_if(Args, TrueLst, FalseLst);
                        _ -> false
                    end
            end
    end.

%% An if is a tautology when each branch is, under what its condition says.
taut_if([Cond, T, E | _], TrueLst, FalseLst) ->
    case truep(Cond, TrueLst) of
        true -> tautologyp(T, TrueLst, FalseLst);
        false ->
            case falsep(Cond, FalseLst) of
                true -> tautologyp(E, TrueLst, FalseLst);
                false ->
                    tautologyp(T, [Cond | TrueLst], FalseLst)
                        andalso tautologyp(E, TrueLst, [Cond | FalseLst])
            end
    end;
taut_if(_, _, _) -> false.

subst0() ->
    [{bind, 4, f(plus(plus(?VA, ?VB), plus(?VC, ?K_ZERO)))},
     {bind, 5, f(times(times(?VA, ?VB), plus(?VC, ?VD)))},
     {bind, 6, f(reverse_(append(append(?VA, ?VB), ?K_NIL)))},
     {bind, 7, equal(plus(?VA, ?VB), difference(?VX, ?VY))},
     {bind, 8, lessp(remainder(?VA, ?VB), member(?VA, length_(?VB)))}].

theorem(XXXX) ->
    implies(and_(implies(XXXX, ?VY),
                 and_(implies(?VY, ?VZ), and_(implies(?VZ, ?VU), implies(?VU, ?VW)))),
            implies(?VX, ?VW)).

test0(XXXX, Table) ->
    tautologyp(rewrite(apply_subst(subst0(), theorem(XXXX)), Table), [], []).

rounds(0, _, Acc) -> Acc;
rounds(I, Table, Acc) ->
    Acc1 = case test0(?VX, Table) of
        true -> Acc + 1;
        false -> Acc
    end,
    rounds(I - 1, Table, Acc1).
