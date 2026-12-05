# frozen_string_literal: true

require_relative "wavegraph/version"

module WaveGraph
  class Error < StandardError; end
  class InvalidPatch < Error; end
  class ClosedError < Error; end

  # Start the audio engine, yield its controls, and shut it down on block exit.
  def self.open(...)
    Host.open(...)
  end

  # Compile UTF-8 .wg source for reuse across multiple hosts.
  def self.compile(source)
    Patch.compile(source)
  end
end

require_relative "wavegraph/native"
require_relative "wavegraph/patch"
require_relative "wavegraph/performance"
require_relative "wavegraph/host"
