defmodule Bench.Mandelbrot do
  @moduledoc """
  Port of benchmarks/flux/mandelbrot.flx (after the Benchmarks Game's
  mandelbrot): 50 iterations a point on an n x n grid, eight pixels a byte,
  and a hash of the bytes printed in place of the PBM file. The Flux
  program's Float copies of the coordinates are the integers converted.
  """

  @hash_mod 1_000_000_007

  def main(args \\ []) do
    n =
      case args do
        [size | _] -> String.to_integer(size)
        [] -> 200
      end

    IO.puts("#{rows(0, :erlang.float(n), n, 0)}")
  end

  # 1 if the point stays bounded for 50 iterations, else 0.
  defp point(_cr, _ci, _zr, _zi, tr, ti, _k) when tr + ti > 4.0, do: 0
  defp point(_cr, _ci, _zr, _zi, _tr, _ti, 0), do: 1

  defp point(cr, ci, zr, zi, tr, ti, k) do
    zi2 = 2.0 * zr * zi + ci
    zr2 = tr - ti + cr
    point(cr, ci, zr2, zi2, zr2 * zr2, zi2 * zi2, k - 1)
  end

  defp row(n, _fn, n, _ci, byte, bits, h) do
    if bits == 0, do: h, else: rem(h * 31 + byte * pow2(8 - bits), @hash_mod)
  end

  defp row(x, fn_, n, ci, byte, bits, h) do
    cr = 2.0 * :erlang.float(x) / fn_ - 1.5
    b = byte * 2 + point(cr, ci, 0.0, 0.0, 0.0, 0.0, 50)

    if bits == 7 do
      row(x + 1, fn_, n, ci, 0, 0, rem(h * 31 + b, @hash_mod))
    else
      row(x + 1, fn_, n, ci, b, bits + 1, h)
    end
  end

  defp pow2(0), do: 1
  defp pow2(k), do: 2 * pow2(k - 1)

  defp rows(n, _fn, n, h), do: h

  defp rows(y, fn_, n, h) do
    ci = 2.0 * :erlang.float(y) / fn_ - 1.0
    rows(y + 1, fn_, n, row(0, fn_, n, ci, 0, 0, h))
  end
end
