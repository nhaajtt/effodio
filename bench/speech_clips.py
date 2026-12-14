"""Makes the clips the speech check needs: silence, hiss, music-like tones, spoken words (Windows' own voice), and
speech after silence and music. Needs FFmpeg and PowerShell.

    python bench/speech_clips.py <output folder>
"""
import subprocess
import sys
from pathlib import Path

out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True)


ffmpeg("-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono", "-t", "30", str(out / "silence.wav"))
ffmpeg("-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.003:r=16000", "-t", "30", str(out / "hiss.wav"))
ffmpeg("-f", "lavfi", "-i", "sine=f=220:r=16000", "-f", "lavfi", "-i", "sine=f=277:r=16000", "-f", "lavfi", "-i",
       "sine=f=330:r=16000", "-filter_complex", "[0][1][2]amix=inputs=3,tremolo=f=2:d=0.6,volume=2", "-t", "30",
       str(out / "music.wav"))
raw = out / "speech-raw.wav"
script = ("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; "
          f"$s.SetOutputToWaveFile('{raw}'); "
          "$s.Speak('The ferry to the island leaves at seven in the morning. Please bring your tickets and a warm coat.'); "
          "$s.Dispose()")
subprocess.run(["powershell", "-NoProfile", "-Command", script], check=True)
ffmpeg("-i", str(raw), "-ac", "1", "-ar", "16000", str(out / "speech.wav"))
ffmpeg("-i", str(out / "silence.wav"), "-i", str(out / "speech.wav"), "-i", str(out / "music.wav"), "-filter_complex",
       "[0]atrim=0:10[a];[1]anull[b];[2]atrim=0:10[c];[a][b][c]concat=n=3:v=0:a=1", "-ar", "16000", "-ac", "1",
       str(out / "mixed.wav"))
raw.unlink()
print("clips in", out)
