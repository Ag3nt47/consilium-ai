param([Parameter(Mandatory)][string]$WavePath)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
        16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
        [System.Speech.AudioFormat.AudioChannel]::Mono
    )
    $voice.SetOutputToWaveFile($WavePath, $format)
    $voice.Speak('The council verified the transcription.')
    $voice.SetOutputToNull()
} finally {
    $voice.Dispose()
}
