namespace FastShot.Testing
{
    using System;

    public enum RunPhase { Countdown, Running, Stopping, RetryWait, Stopped, FinishedNotice, Finished, Closed }
    public enum StopKind { None, ExternalInput, Manual, Restart, Failure, Environment }

    // Pure lifecycle model. All times are monotonic milliseconds.
    public sealed class TestRunState
    {
        public const long StartDelay = 5000;
        public const long RetryIdleDelay = 30000;
        public const long FinishedDelay = 5000;
        private long countdownAt, retryAt, startedAt, endedAt, frozenElapsed;
        public RunPhase Phase { get; private set; }
        public StopKind StopReason { get; private set; }
        public bool PauseNext { get; private set; }

        public void Prepare(long now)
        {
            countdownAt = now;
            frozenElapsed = 0;
            StopReason = StopKind.None;
            Phase = PauseNext ? RunPhase.Stopped : RunPhase.Countdown;
        }

        public void Tick(long now, long lastPhysicalInput, bool held, bool workerReady)
        {
            if (Phase == RunPhase.Countdown)
            {
                countdownAt = Math.Max(countdownAt, lastPhysicalInput);
                if (held) countdownAt = now;
                if (workerReady && !held && now - countdownAt >= StartDelay) Start(now);
            }
            else if (Phase == RunPhase.RetryWait)
            {
                retryAt = Math.Max(retryAt, lastPhysicalInput);
                if (held) retryAt = now;
                if (workerReady && !held && now - retryAt >= RetryIdleDelay) Start(now);
            }
            else if (Phase == RunPhase.FinishedNotice && now - endedAt >= FinishedDelay) Phase = RunPhase.Finished;
        }

        private void Start(long now)
        {
            startedAt = now;
            frozenElapsed = 0;
            StopReason = StopKind.None;
            Phase = RunPhase.Running;
        }

        public long Elapsed(long now) { return Phase == RunPhase.Running ? Math.Max(0, now - startedAt) : frozenElapsed; }
        public int RemainingSeconds(long now)
        {
            long remaining = Phase == RunPhase.Countdown ? StartDelay - (now - countdownAt) : Phase == RunPhase.RetryWait ? RetryIdleDelay - (now - retryAt) : 0;
            return (int)Math.Max(0, (remaining + 999) / 1000);
        }

        public void Stop(long now, StopKind kind)
        {
            if (Phase == RunPhase.Closed) return;
            if (Phase == RunPhase.Running) frozenElapsed = now - startedAt;
            bool busy = Phase == RunPhase.Running || Phase == RunPhase.Stopping;
            if (kind == StopKind.Manual || kind == StopKind.Restart || StopReason == StopKind.None) StopReason = kind;
            if (kind == StopKind.Manual) PauseNext = true;
            Phase = busy ? RunPhase.Stopping : RunPhase.Stopped;
        }

        public void Restart(long now, bool workerBusy)
        {
            PauseNext = false;
            if (workerBusy) { Stop(now, StopKind.Restart); return; }
            StopReason = StopKind.None;
            countdownAt = now;
            Phase = RunPhase.Countdown;
        }

        public void ReadyForRetry(long now)
        {
            if (Phase == RunPhase.Closed) return;
            if (StopReason == StopKind.Manual || PauseNext) Phase = RunPhase.Stopped;
            else if (StopReason == StopKind.Restart) Restart(now, false);
            else { retryAt = now; Phase = RunPhase.RetryWait; }
        }

        public void Pass(long now)
        {
            if (Phase != RunPhase.Running) throw new InvalidOperationException("A stopped attempt cannot pass");
            frozenElapsed = now - startedAt;
            endedAt = now;
            Phase = RunPhase.FinishedNotice;
        }

        public void Close(long now)
        {
            if (Phase == RunPhase.Running) frozenElapsed = now - startedAt;
            Phase = RunPhase.Closed;
            PauseNext = true;
        }
    }
}
