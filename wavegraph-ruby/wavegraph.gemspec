# frozen_string_literal: true

require_relative "lib/wavegraph/version"

Gem::Specification.new do |spec|
  spec.name = "wavegraph"
  spec.version = WaveGraph::VERSION
  spec.authors = ["WaveGraph Developers"]
  spec.summary = "Play WaveGraph patches and control their instruments from Ruby"
  spec.homepage = "https://wavegraph.org"
  repo = "https://github.com/fm1-rust/wavegraph"
  tag = "wavegraph-ruby/v#{spec.version}"
  spec.metadata = {
    "source_code_uri" => "#{repo}/tree/#{tag}/wavegraph-ruby",
    "changelog_uri" => "#{repo}/blob/#{tag}/wavegraph-ruby/CHANGELOG.md"
  }
  spec.licenses = ["Apache-2.0", "MIT"]
  spec.required_ruby_version = ">= 3.1"
  spec.files = %w[README.md CHANGELOG.md LICENSE-APACHE LICENSE-MIT] +
    Dir["lib/**/*.rb", "examples/**/*.{rb,wg}", base: __dir__]
  spec.add_dependency "ffi", "~> 1.17"
end
