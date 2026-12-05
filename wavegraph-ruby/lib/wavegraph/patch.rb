# frozen_string_literal: true

module WaveGraph
  class Patch
    def self.compile(source)
      new(source)
    end

    private_class_method :new

    def initialize(source)
      @lock = Mutex.new
      out = FFI::MemoryPointer.new(:pointer)
      # Don't abandon the pointer between native allocation and transfer to Ruby.
      Thread.handle_interrupt(Object => :never) do
        Native.with_source(source) { |buffer, length| Native.check(Native.compile(buffer, length, out)) }
        @pointer = FFI::AutoPointer.new(out.read_pointer, Native.method(:patch_free))
      end
    end

    def close
      @lock.synchronize do
        Thread.handle_interrupt(Object => :never) { @pointer.free }
      end
      nil
    end

    def closed?
      @lock.synchronize { !@pointer.autorelease? }
    end

    private

    def with_pointer
      @lock.synchronize do
        raise ClosedError, "compiled patch is closed" unless @pointer.autorelease?
        yield @pointer
      end
    end
  end
end
