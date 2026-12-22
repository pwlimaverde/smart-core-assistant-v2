import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/uniao.dart';
import '../../domain/services/juncao_de_contatos.dart';
import 'dialogo_juntar.dart';

/// F5c (plano 47) — revisa os possíveis duplicados, um par por vez: não há
/// "juntar todos". `true` = algum par foi juntado.
Future<bool> abrirDuplicados(
  BuildContext context,
  JuncaoDeContatos juncao,
) async {
  var juntou = false;
  await showDialog<void>(
    context: context,
    builder: (_) =>
        DialogoDuplicados(juncao: juncao, aoJuntar: () => juntou = true),
  );
  return juntou;
}

/// Público para o widget test.
class DialogoDuplicados extends StatefulWidget {
  final JuncaoDeContatos juncao;
  final VoidCallback aoJuntar;

  const DialogoDuplicados({
    super.key,
    required this.juncao,
    required this.aoJuntar,
  });

  @override
  State<DialogoDuplicados> createState() => _DialogoDuplicadosState();
}

class _DialogoDuplicadosState extends State<DialogoDuplicados> {
  List<SugestaoDeUniao>? _sugestoes;
  String? _erro;
  bool _ocupado = false;

  @override
  void initState() {
    super.initState();
    _carregar();
  }

  Future<void> _carregar() async {
    final res = await widget.juncao.sugestoes();
    if (!mounted) return;
    setState(() {
      switch (res) {
        case Success(:final value):
          _sugestoes = value;
          _erro = null;
        case Failure(:final error):
          _sugestoes ??= const [];
          _erro = error.message;
      }
    });
  }

  Future<void> _juntar(SugestaoDeUniao s) async {
    final juntou = await abrirJuncao(
      context,
      widget.juncao,
      contatoA: s.a.id,
      contatoB: s.b.id,
    );
    if (!juntou) return;
    widget.aoJuntar();
    // Os outros pares podem envolver quem acabou de sair.
    if (mounted) await _carregar();
  }

  Future<void> _naoSao(SugestaoDeUniao s) async {
    setState(() {
      _ocupado = true;
      _erro = null;
    });
    final res = await widget.juncao.marcarDistintos(s.a.id, s.b.id);
    if (!mounted) return;
    setState(() {
      _ocupado = false;
      switch (res) {
        case Success():
          _sugestoes = [
            for (final x in _sugestoes ?? const <SugestaoDeUniao>[])
              if (!identical(x, s)) x,
          ];
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Possíveis duplicados'),
    content: SizedBox(
      width: 600,
      height: 460,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (_erro != null) ...[
            Text(
              _erro!,
              key: const ValueKey('erro-dos-duplicados'),
              style: TextStyle(color: context.colors.danger),
            ),
            const SizedBox(height: AppSpacing.sm),
          ],
          Expanded(child: _lista(context)),
        ],
      ),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Fechar'),
      ),
    ],
  );

  Widget _lista(BuildContext context) {
    final sugestoes = _sugestoes;
    if (sugestoes == null) {
      return const Center(child: CircularProgressIndicator());
    }
    if (sugestoes.isEmpty) {
      return const Text('Nenhum possível duplicado agora.');
    }
    return ListView.separated(
      itemCount: sugestoes.length,
      separatorBuilder: (_, _) => const Divider(),
      itemBuilder: (_, i) => _par(context, sugestoes[i]),
    );
  }

  Widget _par(BuildContext context, SugestaoDeUniao s) {
    final motivos = [for (final m in s.motivos) motivosDaSugestao[m] ?? m]
        .join(', ');
    return Column(
      key: ValueKey('duplicado-${s.a.id}-${s.b.id}'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final c in [s.a, s.b])
          Text(
            [
              c.exibicao,
              if (c.telefone.isNotEmpty && c.telefone != c.exibicao) c.telefone,
              if (c.empresa.isNotEmpty) c.empresa,
            ].join(' · '),
            style: const TextStyle(fontWeight: FontWeight.bold),
          ),
        const SizedBox(height: AppSpacing.xs),
        Text(
          '${s.forte ? 'Muito provável' : 'Talvez'}: $motivos.',
          style: Theme.of(context).textTheme.bodySmall,
        ),
        Wrap(
          spacing: AppSpacing.sm,
          children: [
            TextButton(
              key: ValueKey('juntar-par-${s.a.id}-${s.b.id}'),
              onPressed: _ocupado ? null : () => _juntar(s),
              child: const Text('Juntar'),
            ),
            TextButton(
              key: ValueKey('distintos-${s.a.id}-${s.b.id}'),
              onPressed: _ocupado ? null : () => _naoSao(s),
              child: const Text('Não são a mesma pessoa'),
            ),
          ],
        ),
      ],
    );
  }
}
