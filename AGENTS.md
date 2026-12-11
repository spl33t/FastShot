# Interactive Windows tests

- All tests that show windows, depend on foreground state, reserve hotkeys, move the OS cursor or send input use tools/interactive-test-gate.ps1 and Invoke-InteractiveScenario.
- A scenario is a continuous transaction with setup and cleanup. Related end-to-end checks can share a transaction; every retry repeats the entire transaction with fresh test data.
- The persistent topmost controller displays a five-second automatic countdown. Physical input postpones the start. No test input or fixtures may start before it finishes.
- Keep the controller visible while running, with elapsed time. Exclude it from capture. On success freeze the stopwatch and show the result for five seconds.
- Unmarked raw device input interrupts the attempt. Zero device handles are valid for precision touchpads. Injected events use marker 0x46535431 and Connect-InteractiveInputGuard, including its atomic input permit.
- After interruption or failure, retry from the beginning after 30 seconds of physical inactivity. Restart uses a new five-second countdown. Manual Stop (button or visible reserved hotkey) stays stopped until Restart. Closing cancels the suite.
- Do not bypass the controller with automatic button clicks, approval flags or old artifact scripts. Background model/unit tests, builds, inspection and passive smoke checks are exempt.
- Spawn applications with Start-InteractiveProcess and register test-created children. Never register a pre-existing user app for termination. Fixtures have titles starting with FastShot and close in finally before a retry.
- Nested helpers can receive an active session and call RequireActive without a second controller.
- Preserve every attempt as passed, failed, interrupted, cancelled or invalid in artifacts/interactive-test-results. Contamination is not evidence of an app defect; reproduce before changing app behavior or assertions.
- Release only test-owned injected keys/buttons, preserving physical holds. Native input and ownership tracking share the session input permit to prevent Stop races.
- Native palette dragging calibrates from GUI_INMOVESIZE and uses a two-physical-pixel tolerance. Never restore the former arbitrary 40-pixel allowance.
- verify-test-gate.ps1 and verify-input-integrity.ps1 run model checks in the background. Their explicit native options use the same visible controller; lifecycle self-checks may exercise Stop/Restart APIs but never skip the countdown.
