-- One missing half-open sequence range after observing [start, stop).
def remaining (a b start stop : Nat) : List (Nat × Nat) :=
  (if start > a then [(a, min b start)] else []) ++
  (if stop < b then [(max a stop, b)] else [])

def covered (x : Nat) (rs : List (Nat × Nat)) : Prop :=
  ∃ r ∈ rs, r.1 ≤ x ∧ x < r.2

theorem exact_remaining (a b start stop x : Nat) (ordered : start ≤ stop) :
    covered x (remaining a b start stop) ↔
    (a ≤ x ∧ x < b) ∧ ¬ (start ≤ x ∧ x < stop) := by
  unfold remaining
  split <;> split <;> simp [covered] <;> omega

def main : IO Unit := do
  for a in [:9] do
    for b in [a+1:10] do
      for start in [:10] do
        for stop in [start:10] do
          IO.println s!"{a} {b} {start} {stop} {remaining a b start stop}"
