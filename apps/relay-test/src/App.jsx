import { useEffect, useState } from "react";
import { checks } from "./checks.js";

export default function App() {
	const [results, setResults] = useState({});
	const [running, setRunning] = useState(false);

	async function runAll() {
		setRunning(true);
		setResults({});
		for (const check of checks) {
			let result;
			try {
				const timeout = new Promise((_, reject) => setTimeout(() => reject(new Error("timed out")), 15000));
				result = { ok: true, detail: await Promise.race([check.run(), timeout]) };
			} catch (error) {
				result = { ok: false, detail: error.message };
			}
			setResults((previous) => ({ ...previous, [check.id]: result }));
		}
		setRunning(false);
	}

	useEffect(() => {
		runAll();
	}, []);

	return (
		<main>
			<h1>Relay test</h1>
			<p>{location.href}</p>
			<ul>
				{checks.map((check) => {
					const result = results[check.id];
					return (
						<li key={check.id} data-state={result ? (result.ok ? "pass" : "fail") : "pending"}>
							<strong>{check.label}</strong>
							<span>{result ? `${result.ok ? "Passed" : "Failed"}: ${result.detail}` : "Waiting"}</span>
						</li>
					);
				})}
			</ul>
			<button onClick={runAll} disabled={running}>
				{running ? "Running…" : "Run again"}
			</button>
		</main>
	);
}
