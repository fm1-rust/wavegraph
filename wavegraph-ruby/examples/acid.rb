# frozen_string_literal: true

require "wavegraph"

# Count each row "1 e & a". The 303 leaves the first kick of the bar exposed.
bass = %w[
  -  38  38! 45
  38 -   50! 38
  -  41! 38  45
  38 -   48  45!
]
# Kick (36) on every beat, clap (39) on 2 and 4. Each open hat (46)
# lands on the "&" and the closed hat (42) chokes it on the next beat.
drums = %w[
  36+42    - 46 -
  36+39+42 - 46 -
  36+42    - 46 -
  36+39+42 - 46 -
]
patch = <<~WG
  node acid tb303 ch=1 wave=square cutoff=212 resonance=0.94 env=2.8 decay=0.26 accent=0.90 overdrive=0.84 steps=#{bass.join(",")}
  node kit tr909 decay=72 steps=#{drums.join(",")}

  node bassFx strip slot1=saturator slot2=compressor
  connect acid.out bassFx.in
  connect kit.kick bassFx.key

  # The kit mix already includes the kick. Blend in another quarter of its dry signal.
  gain punch kit.kick 32
  mix drums kit.out punch.out
  mix master bassFx.out drums.out
  output left master.out
  output right master.out
WG

bpm = 124
WaveGraph.open(patch, bpm: bpm) do |rack|
  # The DSP clocks both patterns. Ruby moves the 303 cutoff once per beat.
  2.times do
    [32, 40, 52, 68, 84, 100, 74, 48].each do |cutoff|
      rack.cc(74, cutoff, channel: 1)
      sleep 60.0 / bpm
    end
  end
end
