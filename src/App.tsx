import { ShieldCheck } from "lucide-react";

function App() {
  return (
    <main className="flex h-screen flex-col items-center justify-center gap-3 bg-zinc-950 text-zinc-100">
      <ShieldCheck className="size-12 text-emerald-400" />
      <h1 className="text-3xl font-semibold tracking-tight">Verity</h1>
      <p className="text-zinc-400">Don't trust the claim. Verify the work.</p>
    </main>
  );
}

export default App;
