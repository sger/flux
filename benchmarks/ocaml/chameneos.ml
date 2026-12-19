(* Port of benchmarks/flux/chameneos.flx, after the Benchmarks Game's
   chameneos-redux: creature fibers ask a mall fiber for meetings on one
   rendezvous channel, the mall pairs two requests and answers both with the
   complement of their colours, and after n meetings turns every request
   away. Prints the complement table, then the total meetings of a game of
   3 creatures and of 10, both 2n. OCaml's standard library has no fibers,
   so the fibers, the run queue and the channels are a small cooperative
   scheduler on effect handlers, written below; `run` stands for
   run_async_with_workers(1, ...) and plain `fork` for the scope. The
   reply channels are an array indexed by id, and the two yield_now calls
   that work around KI-292 natively are left out, since the run queue is
   drained before `run` returns. *)

(* ---- Scheduler: the same code in ping_pong.ml ---- *)

type _ Effect.t +=
  | Fork : (unit -> unit) -> unit Effect.t
  | Yield : unit Effect.t
  | Suspend : (('a -> unit) -> unit) -> 'a Effect.t

let fork f = Effect.perform (Fork f)
let yield () = Effect.perform Yield

(* Thunks ready to run: a new fiber, or a suspended one to resume. *)
let run_queue : (unit -> unit) Queue.t = Queue.create ()
let ready f = Queue.push f run_queue

(* Each handler case stores the continuation and returns, so control comes
   back to the loop in `run` and the stack doesn't grow. *)
let rec spawn f =
  match f () with
  | () -> ()
  | effect (Fork g), k ->
    ready (fun () -> spawn g);
    ready (fun () -> Effect.Deep.continue k ())
  | effect Yield, k -> ready (fun () -> Effect.Deep.continue k ())
  | effect (Suspend register), k ->
    register (fun v -> ready (fun () -> Effect.Deep.continue k v))
;;

let run main =
  let result = ref None in
  spawn (fun () -> result := Some (main ()));
  while not (Queue.is_empty run_queue) do
    (Queue.pop run_queue) ()
  done;
  Option.get !result
;;

(* A channel of the given capacity; capacity 0 is a rendezvous. A sender
   waiting on a full channel is queued with its value. *)
type 'a chan = {
  capacity : int;
  buffer : 'a Queue.t;
  senders : ('a * (unit -> unit)) Queue.t;
  receivers : ('a option -> unit) Queue.t;
  mutable closed : bool;
}

let make capacity =
  { capacity; buffer = Queue.create (); senders = Queue.create ();
    receivers = Queue.create (); closed = false }
;;

let send c v =
  if not (Queue.is_empty c.receivers) then (Queue.pop c.receivers) (Some v)
  else if Queue.length c.buffer < c.capacity then Queue.push v c.buffer
  else Effect.perform (Suspend (fun resume -> Queue.push (v, resume) c.senders))
;;

let recv c =
  if not (Queue.is_empty c.buffer) then begin
    let v = Queue.pop c.buffer in
    (if not (Queue.is_empty c.senders) then
       let w, resume = Queue.pop c.senders in
       Queue.push w c.buffer;
       resume ());
    Some v
  end
  else if not (Queue.is_empty c.senders) then begin
    let v, resume = Queue.pop c.senders in
    resume ();
    Some v
  end
  else if c.closed then None
  else Effect.perform (Suspend (fun resume -> Queue.push resume c.receivers))
;;

let close c =
  c.closed <- true;
  while not (Queue.is_empty c.receivers) do
    (Queue.pop c.receivers) None
  done
;;

let both left right =
  let c = make 1 in
  fork (fun () -> send c (left ()));
  let b = right () in
  match recv c with
  | Some a -> (a, b)
  | None -> assert false
;;

(* ---- The benchmark ---- *)

let complement a b = if a = b then a else 3 - a - b
let name c = if c = 0 then "blue" else if c = 1 then "red" else "yellow"

(* A request is id * 4 + colour, and an answer the new colour, or -1 once
   the n meetings are over. [waiting] is the request waiting for a partner,
   or -1. *)
let rec mall req replies left stopped creatures waiting =
  if stopped = creatures then ()
  else
    match recv req with
    | None -> ()
    | Some r ->
      if left = 0 then begin
        send replies.(r / 4) (-1);
        mall req replies left (stopped + 1) creatures waiting
      end
      else if waiting < 0 then mall req replies left stopped creatures r
      else begin
        let c = complement (waiting mod 4) (r mod 4) in
        send replies.(waiting / 4) c;
        send replies.(r / 4) c;
        mall req replies (left - 1) stopped creatures (-1)
      end
;;

let rec creature id colour req reply done_ met =
  send req ((id * 4) + colour);
  match recv reply with
  | None -> ()
  | Some c ->
    if c < 0 then send done_ met
    else creature id c req reply done_ (met + 1)
;;

let rec collect done_ k sum =
  if k = 0 then sum
  else
    match recv done_ with
    | Some m -> collect done_ (k - 1) (sum + m)
    | None -> sum
;;

let game n colours =
  let creatures = List.length colours in
  let req = make 0 in
  let done_ = make creatures in
  let replies = Array.init creatures (fun _ -> make 1) in
  fork (fun () -> mall req replies n 0 creatures (-1));
  List.iteri
    (fun id c -> fork (fun () -> creature id c req replies.(id) done_ 0))
    colours;
  collect done_ creatures 0
;;

let () =
  let n = try int_of_string Sys.argv.(1) with _ -> 600 in
  for a = 0 to 2 do
    for b = 0 to 2 do
      Printf.printf "%s + %s -> %s\n" (name a) (name b) (name (complement a b))
    done
  done;
  Printf.printf "%d\n" (run (fun () -> game n [ 0; 1; 2 ]));
  Printf.printf "%d\n" (run (fun () -> game n [ 0; 1; 2; 1; 2; 0; 1; 2; 1; 0 ]))
;;
