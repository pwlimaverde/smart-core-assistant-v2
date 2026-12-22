import 'package:design_system_module/design_system_module.dart';
import 'package:flutter/material.dart';

import '../controllers/sugestao_escrita_controller.dart';

/// Plano 46 — o painel acima do campo: a sugestão pronta, o "Desfazer" e o
/// aviso do primeiro uso. Nas outras fases não ocupa espaço, para a conversa
/// não pular enquanto a pessoa digita.
class BarraDeSugestao extends StatelessWidget {
  final SugestaoEscritaEstado estado;
  final VoidCallback aoUsar;
  final VoidCallback aoDispensar;
  final VoidCallback aoDesfazer;
  final VoidCallback aoEntenderAviso;
  final VoidCallback aoDesligar;

  const BarraDeSugestao({
    super.key,
    required this.estado,
    required this.aoUsar,
    required this.aoDispensar,
    required this.aoDesfazer,
    required this.aoEntenderAviso,
    required this.aoDesligar,
  });

  @override
  Widget build(BuildContext context) {
    final conteudo = switch (estado.fase) {
      FaseDaSugestao.ociosa || FaseDaSugestao.pedindo => null,
      FaseDaSugestao.pronta => _pronta(context),
      FaseDaSugestao.usada => _usada(),
      FaseDaSugestao.aviso => _aviso(context),
    };
    if (conteudo == null) return const SizedBox.shrink();
    final colors = context.colors;
    // Clicar aqui não pode tirar o foco do campo de texto.
    return TextFieldTapRegion(
      child: Container(
        width: double.infinity,
        margin: const EdgeInsets.symmetric(vertical: 4),
        padding: const EdgeInsets.fromLTRB(12, 6, 6, 6),
        decoration: BoxDecoration(
          color: colors.accentSoft,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: colors.border),
        ),
        child: conteudo,
      ),
    );
  }

  Widget _pronta(BuildContext context) {
    final colors = context.colors;
    const estilo = TextStyle(fontSize: 13, height: 1.35);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            Icon(Icons.auto_awesome, size: 14, color: colors.accentHover),
            const SizedBox(width: 6),
            Expanded(
              // Anuncia sem roubar o foco.
              child: Semantics(
                liveRegion: true,
                label: 'Sugestão disponível',
                excludeSemantics: true,
                child: Text(
                  'Sugestão',
                  style: TextStyle(
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                    color: colors.accentHover,
                  ),
                ),
              ),
            ),
            IconButton(
              tooltip: 'Dispensar',
              icon: const Icon(Icons.close, size: 16),
              visualDensity: VisualDensity.compact,
              onPressed: aoDispensar,
            ),
          ],
        ),
        ConstrainedBox(
          // Até 4 linhas; o resto rola.
          constraints: BoxConstraints(
            maxHeight: MediaQuery.textScalerOf(context).scale(13) * 1.35 * 4,
          ),
          child: SingleChildScrollView(
            child: Text(
              estado.sugestao,
              style: estilo.copyWith(color: colors.fgStrong),
            ),
          ),
        ),
        const SizedBox(height: 4),
        Row(
          children: [
            TextButton(onPressed: aoUsar, child: const Text('Usar sugestão')),
            const Spacer(),
            Text(
              'Ctrl+Espaço',
              style: TextStyle(fontSize: 11, color: colors.fgSubtle),
            ),
            const SizedBox(width: 8),
          ],
        ),
      ],
    );
  }

  Widget _usada() => Row(
    children: [
      const Expanded(
        child: Text('Sugestão aplicada.', style: TextStyle(fontSize: 12)),
      ),
      TextButton(onPressed: aoDesfazer, child: const Text('Desfazer')),
    ],
  );

  Widget _aviso(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    mainAxisSize: MainAxisSize.min,
    children: [
      Text(
        'O texto que você digitar será enviado ao serviço de IA da empresa '
        'para sugerir melhorias. Revise antes de usar.',
        style: TextStyle(fontSize: 12, color: context.colors.fgStrong),
      ),
      Wrap(
        children: [
          TextButton(onPressed: aoEntenderAviso, child: const Text('Entendi')),
          TextButton(
            onPressed: aoDesligar,
            child: const Text('Desligar sugestões'),
          ),
        ],
      ),
    ],
  );
}
