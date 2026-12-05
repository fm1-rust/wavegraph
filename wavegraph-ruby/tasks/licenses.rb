# frozen_string_literal: true

require "fileutils"
require "json"
require "open3"

module WaveGraphLicenses
  # Some crates publish the workspace license expression but omit the file.
  # Vendored from RustAudio/dasp@97c3bb9 and madsmtm/objc2@ee9a7ad
  # (including its original objc-rs MIT notice from 9961247).
  FALLBACKS = File.join(__dir__, "notices")

  def self.copy(workspace_root, rust_target, destination)
    host = File.join(workspace_root, "wavegraph", "Cargo.toml")
    flags = ["--manifest-path", host, "--locked", "--no-default-features", "--features", "ffi"]
    tree = output("cargo", "tree", "--color", "never", *flags, "--target", rust_target,
                  "--edges", "normal,no-proc-macro", "--prefix", "none", chdir: workspace_root)
    metadata = output("cargo", "metadata", *flags, "--format-version", "1",
                      "--filter-platform", rust_target, chdir: workspace_root)
    # Cargo metadata covers the workspace. Cargo tree selects the actual
    # normal dependencies of the host for this target and feature set.
    packages = JSON.parse(metadata).fetch("packages").to_h do |pkg|
      label = "#{pkg.fetch('name')} v#{pkg.fetch('version')}"
      label += " (#{File.dirname(pkg.fetch('manifest_path'))})" unless pkg["source"]
      [label, pkg]
    end

    tree.lines.map { |l| l.chomp.delete_suffix(" (*)") }.uniq.sort.each do |label|
      pkg = packages.fetch(label)
      name = pkg.fetch("name")
      directory = File.dirname(pkg.fetch("manifest_path"))
      files = Dir.children(directory).grep(/\A(?:licen[cs]e|copying|copyright|notice|unlicense)(?:$|[._-])/i)
                 .map { |f| File.join(directory, f) }.select { |f| File.file?(f) }
      if files.empty?
        case name
        when "dasp_sample"
          files << File.join(FALLBACKS, "dasp_sample-MIT")
        when /\Aobjc2(?:-|\z)/, "dispatch2", "block2"
          files << File.join(FALLBACKS, "objc2-MIT")
        else
          raise "No license notice found for #{label} in #{directory}"
        end
      end
      if name == "wavegraph-909"
        files.concat(%w[samples/README.md samples/LICENSE-CC0].map { |f| File.join(directory, f) })
      end

      crate_dir = File.join(destination, "#{name}-#{pkg.fetch('version')}")
      FileUtils.mkdir_p(crate_dir)
      FileUtils.cp(files, crate_dir)
    end

    sysroot = output("rustc", "--print", "sysroot", chdir: workspace_root).strip
    FileUtils.cp(File.join(sysroot, "share/doc/rust/COPYRIGHT-library.html"), destination)
  end

  def self.output(*command, chdir:)
    result, status = Open3.capture2(*command, chdir: chdir)
    raise "#{command.first} #{command[1]} failed" unless status.success?
    result
  end
  private_class_method :output
end
