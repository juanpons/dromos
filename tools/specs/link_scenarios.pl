#!/usr/bin/env perl
# Writes each requirement's "Scenarios:" line in specs/FUNCTIONAL-SPECS.md from the @FS tags of
# the scenarios in specs/BEHAVIOUR-SPECS.md, and fails when a requirement has no scenario, a
# scenario names a requirement that does not exist, or an id is used twice.
#
#   perl tools/specs/link_scenarios.pl          rewrite the lines, then check
#   perl tools/specs/link_scenarios.pl --check  check only: fail if a line would change
use strict;
use warnings;

my $check = (@ARGV && $ARGV[0] eq '--check');
my ($fs_path, $bs_path) = ('specs/FUNCTIONAL-SPECS.md', 'specs/BEHAVIOUR-SPECS.md');

sub slurp { open my $f, '<:raw', $_[0] or die "$_[0]: $!\n"; local $/; my $t = <$f>; close $f; $t }

my (%by_fs, %seen_bs, @errors);
for my $line (split /\n/, slurp($bs_path)) {
    next unless $line =~ /^\s*(?:\@\S+\s+)*\@BS-\d+/;
    my ($bs) = $line =~ /\@BS-(\d+)/;
    push @errors, "BS-$bs is used twice" if $seen_bs{$bs}++;
    my @fs = $line =~ /\@FS-(\d+)/g;
    push @errors, "BS-$bs exercises no requirement" unless @fs;
    push @{ $by_fs{$_} }, $bs for @fs;
}

my $text = slurp($fs_path);
my (%seen_fs, $out);
for my $block (split /(?=^#### FS-\d+ )/m, $text) {
    if ($block =~ /^#### FS-(\d+) /) {
        my $fs = $1;
        push @errors, "FS-$fs is used twice" if $seen_fs{$fs}++;
        my @bs = sort { $a <=> $b } @{ $by_fs{$fs} || [] };
        push @errors, "FS-$fs has no scenario" unless @bs;
        my $line = '- **Scenarios:** ' . (@bs ? join(', ', map { "BS-$_" } @bs) : 'none') . ".\n";
        $block =~ s/^- \*\*Scenarios:\*\*[^\n]*\n//m;
        # after the Verify item, which runs to the next blank line
        $block =~ s/(^- \*\*Verify:\*\*.*?\n)(?=\n|\z)/$1$line/ms
            or push @errors, "FS-$fs has no Verify line";
    }
    $out .= $block;
}
for my $fs (sort { $a <=> $b } keys %by_fs) {
    push @errors, "a scenario names FS-$fs, which does not exist" unless $seen_fs{$fs};
}

if ($out ne $text) {
    if ($check) { push @errors, "$fs_path: Scenarios lines are out of date; run tools/specs/link_scenarios.pl" }
    else { open my $f, '>:raw', $fs_path or die; print $f $out; close $f }
}
print scalar(keys %seen_fs), " requirements, ", scalar(keys %seen_bs), " scenarios\n";
if (@errors) { print "$_\n" for @errors; exit 1 }
print "specs: linked\n";
