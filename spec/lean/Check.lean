import Lean
import FreshCredit.Simulator.MasterStability
import FreshCredit.Simulator.BiophysicalCloaking
import FreshCredit.Simulator.EcologicalDynamics

open Lean

def isAllowedAxiom (ax : Name) : Bool :=
  ax == `propext || ax == `Quot.sound || ax == `Classical.choice

def isCompilerGeneratedLemma (name : Name) : Bool :=
  let str := name.toString
  str.endsWith ".inj" ||
  str.endsWith ".injEq" ||
  str.endsWith ".sizeOf_spec" ||
  str.endsWith ".noConfusion" ||
  str.endsWith ".ofNat_ctorIdx" ||
  str.endsWith ".toCtorIdx" ||
  str.endsWith ".casesOn" ||
  str.endsWith ".rec" ||
  str.endsWith ".elim" ||
  str.endsWith ".brecOn" ||
  str.endsWith ".binductionOn"

def main : IO UInt32 := do
  let modules := #[
    { module := `FreshCredit.Simulator.MasterStability },
    { module := `FreshCredit.Simulator.BiophysicalCloaking },
    { module := `FreshCredit.Simulator.EcologicalDynamics }
  ]
  let env ← Lean.importModules modules {}
  let ctx : Core.Context := { fileName := "<spec/lean/Check.lean>", fileMap := FileMap.ofString "" }
  let state : Core.State := { env := env }
  let audit : CoreM Nat := do
    let e ← getEnv
    let mut count := 0
    for (name, cinfo) in e.constants do
      if (`FreshCredit.Simulator).isPrefixOf name then
        if let ConstantInfo.thmInfo _ := cinfo then
          let axioms ← collectAxioms name
          for ax in axioms.toList do
            if !isAllowedAxiom ax then
              throwError s!"[KERNEL VIOLATION] Simulator theorem '{name}' depends on unvetted axiom: '{ax}'"
          if !name.isInternal && !isCompilerGeneratedLemma name then
            count := count + 1
    return count
  let (count, _) ← audit.toIO ctx state
  IO.println s!"Verified Simulator Lean 4 Theorems: {count} (0 sorry, 0 custom axioms)"
  return 0
