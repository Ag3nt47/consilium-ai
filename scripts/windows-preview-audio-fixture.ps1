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
    $speech = @'
<speak version="1.0" xml:lang="en-US" xmlns="http://www.w3.org/2001/10/synthesis">
    <break time="1000ms"/>The council verified the transcription.<break time="1200ms"/>
</speak>
'@
    $voice.SpeakSsml($speech)
    $voice.SetOutputToNull()
} finally {
    $voice.Dispose()
}
