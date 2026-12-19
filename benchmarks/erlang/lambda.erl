-module(lambda).
-export([main/0, main/1]).

%% Port of benchmarks/flux/lambda.flx: an interpreter for a small lambda
%% calculus with environments and closures, multiplying Church numerals.
%% Terms are {var, I}, {lam, B}, {app, F, A}, {lit, N} and {add, A, B};
%% values are {num, N} and {clo, Body, Env}.

main() ->
    run(10).

main([]) ->
    run(10);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rounds(N, 0)]).

nth([], _) -> {num, 0};
nth([V | Rest], I) ->
    case I of
        0 -> V;
        _ -> nth(Rest, I - 1)
    end.

eval({var, I}, Env) -> nth(Env, I);
eval({lam, Body}, Env) -> {clo, Body, Env};
eval({app, F, A}, Env) -> apply_(eval(F, Env), eval(A, Env));
eval({lit, N}, _) -> {num, N};
eval({add, A, B}, Env) -> plus(eval(A, Env), eval(B, Env)).

apply_({clo, Body, Env}, V) -> eval(Body, [V | Env]);
apply_(_, _) -> {num, -1}.

plus({num, X}, {num, Y}) -> {num, X + Y};
plus(_, _) -> {num, -1}.

%% f applied n times to x, with f = {var, 1} and x = {var, 0}.
church_body(0) -> {var, 0};
church_body(N) -> {app, {var, 1}, church_body(N - 1)}.

church(N) -> {lam, {lam, church_body(N)}}.

%% (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0.
product(A, B) ->
    Mul = {lam, {lam, {lam, {app, {var, 2}, {app, {var, 1}, {var, 0}}}}}},
    Succ = {lam, {add, {var, 0}, {lit, 1}}},
    {app, {app, {app, {app, Mul, church(A)}, church(B)}, Succ}, {lit, 0}}.

result({num, N}) -> N;
result(_) -> -1.

rounds(0, Acc) -> Acc;
rounds(I, Acc) ->
    rounds(I - 1, (Acc + result(eval(product(100 + I rem 7, 100), []))) rem 1000000007).
