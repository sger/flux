-module(mandelbrot).
-export([main/0, main/1]).

%% Port of benchmarks/flux/mandelbrot.flx: the Benchmarks Game's mandelbrot
%% on an n x n grid, 50 iterations a point, eight pixels to a byte. Prints a
%% hash of the bytes rather than the PBM file. The Float coordinates are
%% carried beside the Int ones, as in Flux.

-define(HASH_MOD, 1000000007).

main() ->
    run(200).

main([]) ->
    run(200);
main([Arg | _]) ->
    run(list_to_integer(Arg)).

run(N) ->
    io:format("~b~n", [rows(0, 0.0, float(N), N, 0)]).

%% 1 if the point stays bounded for 50 iterations, else 0.
point(_, _, _, _, Tr, Ti, _) when Tr + Ti > 4.0 -> 0;
point(_, _, _, _, _, _, 0) -> 1;
point(Cr, Ci, Zr, Zi, Tr, Ti, K) ->
    Zi2 = 2.0 * Zr * Zi + Ci,
    Zr2 = Tr - Ti + Cr,
    point(Cr, Ci, Zr2, Zi2, Zr2 * Zr2, Zi2 * Zi2, K - 1).

%% Walks a row, shifting each pixel into Byte; every eighth pixel, and the
%% last of the row, adds the byte to the hash.
row(N, _, _, N, _, _, 0, H) ->
    H;
row(N, _, _, N, _, Byte, Bits, H) ->
    (H * 31 + Byte * pow2(8 - Bits)) rem ?HASH_MOD;
row(X, Fx, Fn, N, Ci, Byte, Bits, H) ->
    Cr = 2.0 * Fx / Fn - 1.5,
    B = Byte * 2 + point(Cr, Ci, 0.0, 0.0, 0.0, 0.0, 50),
    case Bits of
        7 -> row(X + 1, Fx + 1.0, Fn, N, Ci, 0, 0, (H * 31 + B) rem ?HASH_MOD);
        _ -> row(X + 1, Fx + 1.0, Fn, N, Ci, B, Bits + 1, H)
    end.

pow2(0) -> 1;
pow2(K) -> 2 * pow2(K - 1).

rows(N, _, _, N, H) ->
    H;
rows(Y, Fy, Fn, N, H) ->
    Ci = 2.0 * Fy / Fn - 1.0,
    rows(Y + 1, Fy + 1.0, Fn, N, row(0, 0.0, Fn, N, Ci, 0, 0, H)).
