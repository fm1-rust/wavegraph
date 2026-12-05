# frozen_string_literal: true

require "minitest/autorun"
require "stringio"
require "timeout"
require "wavegraph"

class WaveGraphTest < Minitest::Test
  SOURCE = <<~WG
    node bass tb303 ch=1
    output left bass.out
    output right bass.out
  WG

  def test_host_owns_its_compiled_patch
    patch = WaveGraph.compile(SOURCE)
    2.times do |i|
      WaveGraph.open(patch, headless: true) do |host|
        patch.close if i == 1
        host.stop
        host.note_on(36, channel: 1)
        host.note_off(36, channel: 1)
        assert_bass_graph(host.socket)
      end
    end
    assert_raises(WaveGraph::ClosedError) { WaveGraph::Host.start(patch, headless: true) }
  ensure
    patch&.close
  end

  def test_open_closes_the_socket_and_propagates_the_block_exception
    peer = observer = nil
    error = assert_raises(RuntimeError) do
      WaveGraph.open(SOURCE, bpm: 130, headless: true) do |host|
        peer = host.socket
        observer = peer.dup
        assert_bass_graph(peer)
        raise "end performance"
      end
    end
    assert_equal "end performance", error.message
    assert_predicate peer, :closed?
    Timeout.timeout(5) { assert_nil observer.read(1) }
  ensure
    observer&.close
  end

  def test_poll_and_join_after_peer_disconnects
    host = WaveGraph::Host.start(headless: true)
    host.socket.close
    complete = host.shutdown(timeout_ms: 0)
    assert_includes [true, false], complete
    refute_predicate host, :closed? unless complete
    assert host.shutdown(timeout_ms: 5_000)
    assert_predicate host, :closed?
  ensure
    host&.shutdown
  end

  def test_compile_and_start_report_diagnostics
    [-> { WaveGraph.compile("?") }, -> { WaveGraph::Host.start("?", headless: true) }].each do |call|
      error = assert_raises(WaveGraph::InvalidPatch, &call)
      assert_match(/line 1/i, error.message)
    end
  end

  def test_midi_helpers_write_complete_length_prefixed_frames
    wire = StringIO.new(+"".b)
    performer = Object.new.extend(WaveGraph::Performance)
    performer.define_singleton_method(:socket) { wire }

    performer.play
    performer.note_on(36, channel: 16, velocity: 127)
    performer.cc(74, 80)
    performer.note_off(36, channel: 16)
    performer.stop

    assert_equal [1, 0xfa, 3, 0x9f, 36, 127, 3, 0xb0, 74, 80, 3, 0x8f, 36, 64, 1, 0xfc],
                 wire.string.bytes
    length = wire.size
    assert_raises(ArgumentError) { performer.note_on(36, velocity: 0) }
    assert_raises(ArgumentError) { performer.cc(128, 0) }
    assert_raises(ArgumentError) { performer.note_off(36, channel: 0) }
    assert_equal length, wire.size
  end

  private

  # Read the snapshot for request 1 directly on the publicly exposed socket.
  def assert_bass_graph(socket)
    query = [12, 0xf0, 0x7d, 0x57, 0x47, 1, 1, 1, 0, 0, 0, 0, 0xf7].pack("C*")
    Timeout.timeout(5) do
      loop do
        socket.write(query)
        kind, payload = read_record(socket)
        break if kind == 2 # Begin
        assert_equal [6, [2]], [kind, payload] # NotReady before the first audio block
        sleep 0.001
      end
      kind, payload = read_record(socket)
      assert_equal 3, kind # Node
      inputs, outputs, name_length = payload[6, 3]
      assert_equal "bass", payload[10 + inputs + outputs, name_length].pack("C*")
      assert_equal 4, read_record(socket).first # Code
      assert_equal 5, read_record(socket).first # End
    end
  end

  def read_record(socket)
    length = socket.read(1).unpack1("C")
    frame = socket.read(length).bytes
    assert_equal [0xf0, 0x7d, 0x57, 0x47, 1], frame.first(5)
    assert_equal [1, 0, 0, 0, 0], frame[6, 5]
    assert_equal 0xf7, frame.last
    # SysEx packs each group of seven bytes with a separate high-bit mask.
    payload = frame[11...-1].each_slice(8).flat_map do |mask, *data|
      data.each_with_index.map { |byte, i| byte | (((mask >> i) & 1) << 7) }
    end
    [frame[5], payload]
  end
end
