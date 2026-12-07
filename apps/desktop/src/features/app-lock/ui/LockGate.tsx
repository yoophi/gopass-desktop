import { useEffect, useRef, useState, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { LuFingerprint, LuLock } from "react-icons/lu";
import { Input } from "@gopass/ui/components/input";
import { plain, primary } from "@/shared/ui/styles";

interface LockState { locked: boolean; biometrics: boolean }

/** Shows the unlock form instead of the app while the age agent is locked. */
export function LockGate({ children }: { children: ReactNode }) {
  const client = useQueryClient();
  // The agent also locks on its own timer, so the state is polled.
  const state = useQuery({ queryKey: ["lock"], queryFn: () => invoke<LockState>("lock_state"), retry: false, refetchInterval: 10_000 });
  const { refetch } = state;
  const locked = state.data?.locked;
  useEffect(() => {
    const check = () => void refetch();
    window.addEventListener("gopass-lock", check);
    return () => window.removeEventListener("gopass-lock", check);
  }, [refetch]);
  // Decrypted entries must not stay in the query cache behind the lock screen.
  useEffect(() => { if (locked) client.removeQueries({ predicate: query => query.queryKey[0] !== "lock" }); }, [locked, client]);
  if (state.isPending) return null;
  // A failing status check falls through to the pages, which already explain a broken gopass setup.
  return locked ? <LockScreen biometrics={state.data!.biometrics} /> : children;
}

function LockScreen({ biometrics }: { biometrics: boolean }) {
  const client = useQueryClient();
  const [password, setPassword] = useState("");
  const [stored] = useState(() => localStorage.getItem("touchId") === "on");
  const [remember, setRemember] = useState(stored);
  const done = () => client.invalidateQueries({ queryKey: ["lock"] });
  const unlock = useMutation({
    mutationFn: () => invoke("unlock", { password, remember: biometrics && remember }),
    onSuccess: () => { localStorage.setItem("touchId", biometrics && remember ? "on" : "off"); return done(); },
  });
  const touch = useMutation({ mutationFn: () => invoke("unlock_with_touch_id"), onSuccess: done });
  // Asks for Touch ID once per lock, as soon as the window has focus; a cancelled prompt must not come back on its own.
  const asked = useRef(false);
  const { mutate: askTouch } = touch;
  useEffect(() => {
    if (!biometrics || !stored) return;
    const ask = () => { if (!asked.current && document.hasFocus()) { asked.current = true; askTouch(); } };
    ask();
    window.addEventListener("focus", ask);
    return () => window.removeEventListener("focus", ask);
  }, [biometrics, stored, askTouch]);
  const error = unlock.error ?? touch.error;
  return (
    <main className="grid min-h-screen place-items-center bg-[#183329] p-6">
      <form className="grid w-full max-w-sm gap-4 rounded-xl bg-white p-6 shadow-xl" onSubmit={event => { event.preventDefault(); touch.reset(); unlock.mutate(); }}>
        <h1 className="flex items-center gap-2 text-lg font-semibold"><LuLock aria-hidden />저장소가 잠겨 있습니다</h1>
        <Input type="password" autoFocus aria-label="age 비밀번호" placeholder="age 비밀번호" value={password} onChange={event => setPassword(event.target.value)} />
        {biometrics && <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={remember} onChange={event => setRemember(event.target.checked)} />다음부터 Touch ID로 잠금 해제
        </label>}
        {error && <p role="alert" className="text-sm text-destructive">{String(error)}</p>}
        <div className="flex gap-2">
          <button className={primary} disabled={!password || unlock.isPending}>잠금 해제</button>
          {biometrics && stored && <button type="button" className={plain + " flex items-center gap-2"} disabled={touch.isPending}
            onClick={() => { unlock.reset(); touch.mutate(); }}><LuFingerprint aria-hidden />Touch ID</button>}
        </div>
      </form>
    </main>
  );
}
