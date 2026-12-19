(* Port of benchmarks/flux/ping_pong.flx: two fibers pass a number back and
   forth over two rendezvous channels, n round trips. The pinger sends 1..n
   and sums the answers, the ponger answers each v with v + 1 and counts
   them. OCaml's standard library has no fibers, so the fibers, the run
   queue and the channels are a small cooperative scheduler on effect
   handlers, written below; `run` stands for run_async_with_workers(1, ...).
   `both` forks its left side and collects its result on a channel. *)

(* ---- Scheduler: the same code in chameneos.ml ---- *)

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

let rec pinger ping pong i n sum =
  if i > n then begin
    close ping;
    sum
  end
  else begin
    send ping i;
    match recv pong with
    | Some v -> pinger ping pong (i + 1) n (sum + v)
    | None -> sum
  end
;;

let rec ponger ping pong count =
  match recv ping with
  | Some v ->
    send pong (v + 1);
    ponger ping pong (count + 1)
  | None -> count
;;

let game n =
  let ping = make 0 in
  let pong = make 0 in
  both (fun () -> ponger ping pong 0) (fun () -> pinger ping pong 1 n 0)
;;

let () =
  let n = try int_of_string Sys.argv.(1) with _ -> 1000 in
  let count, sum = run (fun () -> game n) in
  Printf.printf "%d\n%d\n" count sum
;;
