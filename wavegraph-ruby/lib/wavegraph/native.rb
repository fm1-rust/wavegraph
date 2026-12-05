# frozen_string_literal: true

require "ffi"

module WaveGraph
  module Native
    extend FFI::Library

    bundled = File.join(__dir__, "native", FFI.map_library_name("wavegraph"))
    library = ENV.fetch("WAVEGRAPH_LIBRARY") { File.file?(bundled) ? bundled : "wavegraph" }
    begin
      ffi_lib library
    rescue LoadError => error
      raise LoadError, "Could not load #{library.inspect}. Install the matching WaveGraph platform gem " \
                       "or set WAVEGRAPH_LIBRARY to the host shared library.\n#{error.message}"
    end

    attach_function :last_error, :wavegraph_last_error, [], :string
    attach_function :compile, :wavegraph_compile, [:pointer, :size_t, :pointer], :int32, blocking: true
    attach_function :patch_free, :wavegraph_patch_free, [:pointer], :void
    attach_function :host_start, :wavegraph_host_start,
      [:int, :pointer, :uint16, :bool, :pointer], :int32, blocking: true
    attach_function :host_start_source, :wavegraph_host_start_source,
      [:int, :pointer, :size_t, :uint16, :bool, :pointer], :int32, blocking: true
    attach_function :host_shutdown, :wavegraph_host_shutdown, [:pointer, :uint32], :int32, blocking: true

    TIMEOUT = 3

    def self.check(status)
      return if status.zero?

      error = case status
              when 1 then ArgumentError
              when 2 then InvalidPatch
              else Error
              end
      raise error, last_error.force_encoding(Encoding::UTF_8)
    end

    def self.with_source(source)
      raise TypeError, "source must be a String of .wg bytes" unless source.is_a?(String)

      # The native call releases the GVL. Keep a private, stable copy even when
      # another Ruby thread mutates the caller's string.
      buffer = FFI::MemoryPointer.from_string(source)
      yield buffer, buffer.size - 1 # omit the trailing NUL
    end
  end

  private_constant :Native
end
