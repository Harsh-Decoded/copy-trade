// Two short tones for a red problem, made here: no sound file is needed.
const TONES = [
  { hertz: 880, at: 0 },
  { hertz: 660, at: 0.18 },
]
const LASTS = 0.16

export function playAlert() {
  const audio = new AudioContext()
  for (const { hertz, at } of TONES) {
    const tone = audio.createOscillator()
    const loudness = audio.createGain()
    const start = audio.currentTime + at
    tone.frequency.value = hertz
    loudness.gain.setValueAtTime(0.2, start)
    loudness.gain.exponentialRampToValueAtTime(0.001, start + LASTS)
    tone.connect(loudness).connect(audio.destination)
    tone.start(start)
    tone.stop(start + LASTS)
  }
  setTimeout(() => void audio.close(), 1_000)
}
